import PhoneBoxKit
import SwiftUI

struct WorkCard: View {
    let type: String
    @ObservedObject var feed: PanelFeed
    let model: PanelModel
    let options: Value
    @Environment(\.dinggaoStage) private var stage
    @Environment(\.scenePhase) private var scenePhase
    @State private var detail: Value?

    var body: some View {
        let github = type == "github"
        if github {
            githubBody
        } else {
            sessionsBody
        }
    }

    private var sessionsBody: some View {
        let sessions = feed.value["sessions"].list.sorted { lhs, rhs in
            let a = DinggaoSessionStatus(rawStatus: lhs["status"].string).sortRank
            let b = DinggaoSessionStatus(rawStatus: rhs["status"].string).sortRank
            return a == b ? lhs["since"].int() > rhs["since"].int() : a < b
        }
        let activeSessions = sessions.filter { DinggaoSessionStatus(rawStatus: $0["status"].string).isActive }
        let idleSessions = sessions.filter { !DinggaoSessionStatus(rawStatus: $0["status"].string).isActive }
        let waitingCount = sessions.filter { DinggaoSessionStatus(rawStatus: $0["status"].string) == .waiting }.count
        let failedCount = sessions.filter { DinggaoSessionStatus(rawStatus: $0["status"].string) == .failed }.count
        let workingCount = sessions.filter {
            let st = DinggaoSessionStatus(rawStatus: $0["status"].string)
            return st == .busy || st == .shell
        }.count
        let listOnly = options["layout"].string == "list"
        let animationsEnabled = !model.night && scenePhase == .active
        let now = Date()

        return VStack(alignment: .leading, spacing: 10) {
            DinggaoSessionsHeader(
                activeCount: workingCount,
                waitingCount: waitingCount,
                failedCount: failedCount,
                idleCount: idleSessions.count
            )

            if sessions.isEmpty {
                CardEmpty("没有活跃会话", "terminal")
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                ScrollView(.vertical, showsIndicators: false) {
                    VStack(alignment: .leading, spacing: 8) {
                        if !activeSessions.isEmpty {
                            let activeColumns = listOnly
                                ? [GridItem(.flexible())]
                                : [GridItem(.adaptive(minimum: 280), spacing: 8)]
                            LazyVGrid(columns: activeColumns, spacing: 8) {
                                ForEach(activeSessions.indices, id: \.self) { i in
                                    let s = activeSessions[i]
                                    Button {
                                        detail = s
                                    } label: {
                                        DinggaoSessionRowCard(
                                            session: s,
                                            now: now,
                                            animationsEnabled: animationsEnabled
                                        )
                                    }
                                    .buttonStyle(.plain)
                                }
                            }
                        }

                        if !activeSessions.isEmpty && !idleSessions.isEmpty {
                            HStack(spacing: 8) {
                                Text("近期空闲")
                                    .font(.system(size: 11, weight: .semibold))
                                    .tracking(0.4)
                                    .foregroundColor(stage.inkTertiary)
                                Rectangle()
                                    .fill(stage.hairline)
                                    .frame(height: 0.75)
                            }
                            .padding(.top, 4)
                        }

                        if !idleSessions.isEmpty {
                            let columns = listOnly
                                ? [GridItem(.flexible())]
                                : [GridItem(.adaptive(minimum: 245), spacing: 8)]
                            LazyVGrid(columns: columns, spacing: 8) {
                                ForEach(idleSessions.indices, id: \.self) { i in
                                    let s = idleSessions[i]
                                    Button {
                                        detail = s
                                    } label: {
                                        DinggaoSessionRowCard(
                                            session: s,
                                            now: now,
                                            animationsEnabled: animationsEnabled
                                        )
                                    }
                                    .buttonStyle(.plain)
                                }
                            }
                        }
                    }
                    .padding(.bottom, 2)
                }
            }
        }
        .padding(.horizontal, 15)
        .padding(.vertical, 13)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .overlay(alignment: .top) {
            if stage.isDark {
                LinearGradient(
                    colors: [.clear, stage.specularTop, .clear],
                    startPoint: .leading,
                    endPoint: .trailing
                )
                .frame(height: 0.85)
                .padding(.horizontal, 16)
                .allowsHitTesting(false)
            }
        }
        .sheet(isPresented: Binding(get: { detail != nil }, set: { if !$0 { detail = nil } })) {
            if let item = detail {
                SessionDetail(original: item, model: model, feed: feed)
                    .environment(\.dinggaoStage, stage)
            }
        }
    }

    private var githubBody: some View {
        let g = feed.value["github"]
        let notifCount: Int? = g["notifications"].double.flatMap { raw in
            guard raw.isFinite else { return nil }
            let clamped = min(max(0.0, raw.rounded()), Double(Int.max / 2))
            return Int(clamped)
        }

        return VStack(alignment: .leading, spacing: 10) {
            DinggaoGitHubHeader(
                username: g["user"].string,
                notifications: notifCount
            )

            if !g["error"].string.isEmpty {
                CardEmpty(g["error"].string, "exclamationmark.triangle")
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if g["user"].string.isEmpty {
                CardEmpty("请在电脑上连接 GitHub", "arrow.triangle.branch")
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                ScrollView(.vertical, showsIndicators: false) {
                    LazyVStack(alignment: .leading, spacing: 10) {
                        githubSection(
                            title: "待审查请求",
                            emptyText: "没有待审查的请求",
                            rows: g["reviewRequests"].list,
                            emphasizesReview: true
                        )
                        githubSection(
                            title: "我的拉取请求",
                            emptyText: "暂无未关闭的拉取请求",
                            rows: g["myPrs"].list,
                            emphasizesReview: false
                        )
                        if options["notifications"].bool() {
                            githubSection(
                                title: "通知",
                                emptyText: "暂无未读通知",
                                rows: g["notificationItems"].list,
                                emphasizesReview: false
                            )
                        }
                    }
                    .padding(.bottom, 2)
                }
            }
        }
        .padding(.horizontal, 15)
        .padding(.vertical, 13)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .overlay(alignment: .top) {
            if stage.isDark {
                LinearGradient(
                    colors: [.clear, stage.specularTop, .clear],
                    startPoint: .leading,
                    endPoint: .trailing
                )
                .frame(height: 0.85)
                .padding(.horizontal, 16)
                .allowsHitTesting(false)
            }
        }
    }

    @ViewBuilder
    private func githubSection(title: String, emptyText: String, rows: [Value], emphasizesReview: Bool) -> some View {
        VStack(alignment: .leading, spacing: 7) {
            DinggaoGitHubSectionHeader(
                title: title,
                count: rows.count,
                highlightWhenNonEmpty: emphasizesReview
            )
            if rows.isEmpty {
                DinggaoGitHubEmptyRow(text: emptyText)
            } else {
                VStack(spacing: 7) {
                    ForEach(rows.indices, id: \.self) { i in
                        let r = rows[i]
                        DinggaoGitHubPRRow(
                            item: r,
                            updatedText: moment(r["updated"]),
                            emphasizesReview: emphasizesReview
                        )
                    }
                }
            }
        }
    }
}

private struct SessionDetail: View {
    let original: Value
    let model: PanelModel
    @ObservedObject var feed: PanelFeed
    @State private var conversation = Value.null
    @State private var failed = false
    @State private var expanded = false
    @Environment(\.scenePhase) private var phase
    @Environment(\.dismiss) var dismiss
    var body: some View {
        let live = feed.value["sessions"].list.first { $0["id"] == original["id"] }
        let item = live ?? original
        let claude = item["tool"].string.lowercased() == "claude"
        CompatNavigation {
            List {
                if live == nil { Text("此会话已结束或已从列表移除") }
                ForEach(
                    [
                        "tool", "project", "model", "effort", "status", "totalTokens", "inputTokens",
                        "cachedInputTokens", "outputTokens", "reasoningTokens", "contextWindow", "lastTool",
                        "waitingFor", "outcome",
                    ], id: \.self
                ) { key in
                    let raw = item[key].string
                    if !raw.isEmpty {
                        InfoRow(
                            DinggaoSessionFormat.fieldLabel(for: key),
                            value: DinggaoSessionFormat.formatFieldValue(
                                key: key,
                                rawString: raw,
                                numericValue: item[key].double
                            )
                        )
                    }
                }
                if item["tool"].string.lowercased() == "workbuddy" {
                    let wb = feed.value["workbuddy"]
                    if wb["installed"] != .null { InfoRow("Hook", value: wb["installed"].bool() ? "已安装" : "未安装") }
                    if wb["approvals"] != .null { InfoRow("电脑审批", value: wb["approvals"].bool() ? "已启用" : "未启用") }
                    DetailLine("最近心跳", moment(item["heartbeat"]))
                }
                if claude && live != nil { history }
            }.navigationTitle(item.first("title", "name", "project")).navigationBarTitleDisplayMode(.inline)
                .toolbar { Button("完成") { dismiss() } }
                .task(id: phase == .active && claude && live != nil) {
                    guard phase == .active, claude, live != nil else {
                        conversation = .null
                        return
                    }
                    while !Task.isCancelled {
                        let reply = await model.client.request(
                            method: "GET", pathAndQuery: "/api/work/conversation?id=" + original["id"].string.encoded)
                        guard !Task.isCancelled else { return }
                        let value = reply.flatMap { $0.status == 200 ? Value.parse($0.body) : nil } ?? .null
                        failed = value == .null
                        if conversation != value { conversation = value }
                        try? await Task.sleep(nanoseconds: 3_000_000_000)
                    }
                }
        }
    }
    @ViewBuilder private var history: some View {
        if failed {
            Text("读取对话失败，正在重试")
        } else if conversation == .null {
            ProgressView()
        } else if !conversation["enabled"].bool() {
            Text("电脑未开启 Claude 对话共享")
        } else {
            let steps = Array(conversation["steps"].list.reversed().prefix(6))
            if !steps.isEmpty {
                Section("最近步骤") {
                    ForEach(steps.indices, id: \.self) { i in
                        let step = steps[i]
                        DetailLine(
                            step["tool"].string,
                            joined(step["running"].bool() ? "运行中" : "", step["detail"].string, moment(step["at"])))
                    }
                }
            }
            let all = conversation["messages"].list
            let rows =
                expanded ? all : ["user", "assistant"].compactMap { role in all.last { $0["role"].string == role } }
            Section("对话") {
                if all.isEmpty { Text("暂无消息") }
                ForEach(rows.indices, id: \.self) { i in
                    VStack(alignment: .leading) {
                        Text(rows[i]["role"].string).font(.caption.bold()).foregroundStyle(.secondary)
                        Text(rows[i].first("text", "content")).lineLimit(expanded ? nil : 6).textSelection(.enabled)
                    }
                }
                if !all.isEmpty { Button(expanded ? "收起" : "展开全部 \(all.count) 条消息") { expanded.toggle() } }
            }
        }
    }
}

struct ProcessCard: View {
    @ObservedObject var feed: PanelFeed
    let model: PanelModel
    let allowKill: Bool
    @Environment(\.dinggaoStage) private var stage
    @State private var group = ""
    @State private var byMemory = false

    var body: some View {
        let rows = feed.value["groups"].list.sorted { a, b in
            let key = byMemory ? "memMb" : "cpu"
            return (a[key].double ?? 0) > (b[key].double ?? 0)
        }
        let breakdownEntries: [(name: String, value: Double)] = rows.map { row in
            (
                name: row.first("title", "name"),
                value: byMemory ? (row["memMb"].double ?? 0) : (row["cpu"].double ?? 0)
            )
        }
        let segments = DinggaoProcessBreakdown.compute(entries: breakdownEntries, maxTop: 4)
        let peakMetric = max(1.0, rows.first.map { byMemory ? ($0["memMb"].double ?? 0) : ($0["cpu"].double ?? 0) } ?? 1.0)
        let totalCount = feed.value["total"].int()
        let shape = RoundedRectangle(cornerRadius: 20, style: .continuous)

        VStack(alignment: .leading, spacing: 10) {
            // Architectural Header + Tactile 60fps Sliding Sort Pill (CPU / 内存)
            HStack(spacing: 10) {
                HStack(spacing: 6) {
                    Image(systemName: "slider.horizontal.3")
                        .font(.system(size: 11.5, weight: .semibold))
                        .foregroundColor(stage.focalAccent)
                    Text("进程")
                        .font(.system(size: 12.5, weight: .semibold))
                        .tracking(0.4)
                        .foregroundColor(stage.inkSecondary)
                }

                if !rows.isEmpty {
                    let badgeText = totalCount > 0 ? "\(rows.count) 组 · \(totalCount) 进程" : "\(rows.count) 组"
                    Text(badgeText)
                        .font(.system(size: 11, weight: .medium, design: .monospaced))
                        .monospacedDigit()
                        .foregroundColor(stage.inkTertiary)
                        .lineLimit(1)
                }

                Spacer(minLength: 4)

                DinggaoProcessSortSegment(byMemory: $byMemory)
            }
            .frame(minHeight: 44)

            if rows.isEmpty {
                CardEmpty("正在采集进程数据…", "cpu")
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                // Top-4 Monochrome Storage Breakdown Bar
                DinggaoProcessBreakdownBar(segments: segments, byMemory: byMemory)

                // Adaptive 2-Column Precision Process Row Cards (>= 54 pt touch targets)
                ScrollView(.vertical, showsIndicators: false) {
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: 340), spacing: 10)], spacing: 8) {
                        ForEach(rows.indices, id: \.self) { i in
                            let row = rows[i]
                            Button {
                                group = row["name"].string
                            } label: {
                                DinggaoProcessRowCard(
                                    rank: i + 1,
                                    row: row,
                                    byMemory: byMemory,
                                    peakMetric: peakMetric
                                )
                            }
                            .buttonStyle(.plain)
                        }
                    }
                    .padding(.bottom, 2)
                }
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 14)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(shape.fill(stage.surface))
        .clipShape(shape)
        .overlay(shape.strokeBorder(stage.hairline, lineWidth: 0.85))
        .overlay(alignment: .top) {
            if stage.isDark {
                LinearGradient(
                    colors: [.clear, stage.specularTop, .clear],
                    startPoint: .leading,
                    endPoint: .trailing
                )
                .frame(height: 0.85)
                .padding(.horizontal, 18)
                .allowsHitTesting(false)
            }
        }
        .shadow(
            color: (stage.isDark || model.display["noShadows"].bool())
                ? .clear : Color(panelHex: "0F172A").opacity(0.055),
            radius: 14, x: 0, y: 6
        )
        .shadow(
            color: (stage.isDark || model.display["noShadows"].bool())
                ? .clear : Color(panelHex: "2563EB").opacity(0.05),
            radius: 8, x: 0, y: 2
        )
        .sheet(isPresented: Binding(get: { !group.isEmpty }, set: { if !$0 { group = "" } })) {
            ProcessDetail(name: group, model: model, allowKill: allowKill)
                .environment(\.dinggaoStage, stage)
        }
    }
}

private struct ProcessDetail: View {
    let name: String
    let model: PanelModel
    let allowKill: Bool
    @Environment(\.dismiss) private var dismiss
    @State private var data: Value = .null
    @State private var target: Int?
    @State private var busy = false
    var body: some View {
        let instances = data["instances"].list
        CompatNavigation {
            List {
                if instances.isEmpty { Text(data == .null ? "正在查询" : "暂无进程") }
                ForEach(instances.indices, id: \.self) { i in
                    let row = instances[i]
                    HStack(spacing: 12) {
                        VStack(alignment: .leading, spacing: 3) {
                            Text(row.first("session", "window", "args").or(name))
                                .font(.subheadline.weight(.medium))
                                .lineLimit(3)
                            Text(
                                "PID \(row["pid"].int()) · \(DinggaoProcessFormat.memory(mb: row["memMb"].double ?? 0))"
                            )
                            .font(.caption.monospacedDigit())
                            .foregroundStyle(.secondary)
                        }
                        Spacer()
                        if allowKill && !data["locked"].bool() && !row["locked"].bool() && row["pid"].int() > 0 {
                            Button("结束", role: .destructive) { target = row["pid"].int() }
                                .buttonStyle(.bordered)
                                .frame(minHeight: 44)
                                .disabled(busy)
                        }
                    }
                }
            }
            .navigationTitle(name).navigationBarTitleDisplayMode(.inline).toolbar { Button("完成") { dismiss() } }
            .alert(
                "结束进程？", isPresented: Binding(get: { target != nil }, set: { if !$0 { target = nil } }),
                presenting: target
            ) { pid in
                Button("取消", role: .cancel) {}
                Button("结束", role: .destructive) {
                    busy = true
                    model.send("procs/kill?pid=\(pid)") { _ in
                        busy = false
                        dismiss()
                    }
                }
            } message: { pid in
                Text("\(name) · PID \(pid) 可能有未保存的数据。")
            }
            .task {
                while !Task.isCancelled {
                    if let reply = await model.client.request(
                        method: "GET", pathAndQuery: "/api/procs/detail?name=" + name.encoded),
                        reply.status == 200
                    {
                        data = Value.parse(reply.body)
                    }
                    try? await Task.sleep(nanoseconds: 2_000_000_000)
                }
            }
        }
    }
}
