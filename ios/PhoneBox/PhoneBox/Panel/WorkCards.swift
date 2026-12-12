import PhoneBoxKit
import SwiftUI

struct WorkCard: View {
    let type: String
    @ObservedObject var feed: PanelFeed
    let model: PanelModel
    let options: Value
    @State private var detail: Value?
    var body: some View {
        let github = type == "github"
        let g = feed.value["github"]
        let order = ["waiting", "failed", "busy", "shell", "completed", "stopped", "idle"]
        let sessions = feed.value["sessions"].list.sorted {
            let a = order.firstIndex(of: $0["status"].string) ?? order.count
            let b = order.firstIndex(of: $1["status"].string) ?? order.count
            return a == b ? $0["since"].int() > $1["since"].int() : a < b
        }
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 10) {
                PanelCaption(name: github ? "GitHub" : "会话", color: Color(panelHex: github ? "cbd5e1" : "d97757"))
                if github {
                    if !g["user"].string.isEmpty { Text("@" + g["user"].string).foregroundColor(.panelMuted) }
                    Spacer()
                    if g["notifications"].double != nil {
                        Label(g["notifications"].string, systemImage: "bell").padding(.horizontal, 8).frame(height: 18)
                            .background(
                                Color.primary.opacity(20.0 / 255),
                                in: RoundedRectangle(cornerRadius: 8, style: .circular))
                    }
                } else {
                    let idle = sessions.filter { $0["status"].string == "idle" }.count
                    Text("\(sessions.count-idle) 个进行中 · \(idle) 个空闲").foregroundColor(.panelMuted)
                }
            }.font(.system(size: 11.5)).monospacedDigit().lineLimit(1).frame(height: github ? 18 : 14).padding(
                .bottom, github ? 3 : 0)
            if github {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 3) {
                        if !g["error"].string.isEmpty {
                            CardEmpty(g["error"].string)
                        } else if g["user"].string.isEmpty {
                            CardEmpty("请在电脑上连接 GitHub")
                        } else {
                            prs("待审查请求", g["reviewRequests"].list)
                            prs("我的拉取请求", g["myPrs"].list)
                            if options["notifications"].bool() { prs("通知", g["notificationItems"].list) }
                        }
                    }
                }
            } else if sessions.isEmpty {
                CardEmpty("没有活跃会话", "terminal")
            } else {
                ScrollView {
                    let columns =
                        options["layout"].string == "list"
                        ? [GridItem(.flexible())] : [GridItem(.adaptive(minimum: 165), spacing: 8)]
                    LazyVGrid(columns: columns, spacing: 6) {
                        ForEach(sessions.indices, id: \.self) { i in
                            let s = sessions[i]
                            Button {
                                detail = s
                            } label: {
                                session(s)
                            }.buttonStyle(.plain)
                        }
                    }
                }
            }
        }.padding(.horizontal, 13).padding(.vertical, 11).frame(maxHeight: .infinity, alignment: .top)
            .sheet(isPresented: Binding(get: { detail != nil }, set: { if !$0 { detail = nil } })) {
                if let item = detail { SessionDetail(original: item, model: model, feed: feed) }
            }
    }
    private func session(_ s: Value) -> some View {
        let status = s["status"].string
        let color = statusColor(status)
        let minutes = max(0, (Int(Date().timeIntervalSince1970) - s["since"].int() / 1000) / 60)
        let tool = s["tool"].string
        return HStack(spacing: 8) {
            Circle().fill(color).frame(width: 8, height: 8).shadow(color: status == "idle" ? .clear : color, radius: 4)
            Text(
                ["codex": "◎", "antigravity": "✦", "claude": "✳", "cursor": "◆"][tool]
                    ?? String(tool.prefix(1)).uppercased()
            ).font(.system(size: 12)).frame(width: 14).foregroundColor(
                tool == "antigravity" ? Color(panelHex: "38bdf8") : .panelText)
            VStack(alignment: .leading, spacing: 0) {
                Text(s.first("title", "project", "name", "tool")).font(.system(size: 12.5, weight: .semibold)).frame(
                    height: 16)
                Text(joined(s.first("model", "waitingFor", "lastTool").or(tool), s["effort"].string)).font(
                    .system(size: 10)
                ).foregroundColor(.panelMuted).frame(height: 13)
            }.frame(maxWidth: .infinity, alignment: .leading)
            if s["since"].double != nil {
                Text(minutes == 0 ? "现在" : minutes < 60 ? "\(minutes) 分" : "\(minutes/60) 小时 \(minutes%60) 分").font(
                    .system(size: 11)
                ).foregroundColor(status == "busy" ? Color(panelHex: "fcd34d") : .panelMuted).fixedSize()
            }
        }.lineLimit(1).padding(.horizontal, 11).frame(height: 44)
            .background(Color.primary.opacity(9.0 / 255), in: RoundedRectangle(cornerRadius: 10, style: .circular))
            .opacity(
                status == "idle" ? 0.62 : 1
            )
            .contentShape(Rectangle()).accessibilityValue(status)
    }
    private func statusColor(_ status: String) -> Color {
        switch status {
        case "busy": return Color(panelHex: "f59e0b")
        case "shell": return Color(panelHex: "60a5fa")
        case "waiting": return Color(panelHex: "ef4444")
        case "completed": return .green
        case "failed": return .red
        default: return .panelDim
        }
    }
    @ViewBuilder private func prs(_ title: String, _ rows: [Value]) -> some View {
        HStack {
            Text(title).tracking(1.05).font(.system(size: 10.5, weight: .semibold)).foregroundColor(.panelMuted)
            Spacer()
            Text(String(rows.count)).font(.system(size: 10.5, weight: .bold))
        }.frame(height: 13)
        if rows.isEmpty {
            Text(title == "待审查请求" ? "没有待审查的请求" : title == "通知" ? "暂无通知" : "暂无未关闭的拉取请求").font(.system(size: 12)).frame(
                height: 22
            ).padding(.bottom, 5)
        } else {
            ForEach(rows.indices, id: \.self) { i in
                let r = rows[i]
                let repo = r["repo"].string
                let path = r["type"].string == "Issue" ? "issues" : "pull"
                let number = r["number"].int()
                let label = VStack(alignment: .leading, spacing: 4) {
                    Text((r["draft"].bool() ? "草稿 · " : "") + r["title"].string).font(.subheadline.weight(.medium))
                        .lineLimit(2)
                    Text(
                        [
                            repo, number > 0 ? "#\(number)" : "", r["author"].string, r["ci"].string,
                            r["review"].string, r["reason"].string, moment(r["updated"]),
                        ].filter { !$0.isEmpty }
                            .joined(separator: " · ")
                    )
                    .font(.caption).foregroundStyle(.secondary).lineLimit(1)
                }
                if let url = URL(string: "https://github.com/" + repo + "/\(path)/\(number)"), url.host == "github.com",
                    number > 0, ["", "PullRequest", "Issue"].contains(r["type"].string)
                {
                    Link(destination: url) { label }.foregroundColor(.primary)
                } else {
                    label
                }
                Divider()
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
                    if !item[key].string.isEmpty { InfoRow(key, value: item[key].string) }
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
    @State private var group = ""
    @State private var byMemory = false
    var body: some View {
        let rows = feed.value["groups"].list.sorted { a, b in
            let key = byMemory ? "memMb" : "cpu"
            return (a[key].double ?? 0) > (b[key].double ?? 0)
        }
        VStack(spacing: 8) {
            HStack(spacing: 12) {
                PanelCaption(name: "进程", color: Color(panelHex: "f472b6"))
                if !rows.isEmpty { Text("\(rows.count) 组").font(.system(size: 12)).foregroundColor(.panelMuted) }
                Spacer(minLength: 0)
                HStack(spacing: 0) {
                    ForEach([false, true], id: \.self) { memory in
                        Button {
                            byMemory = memory
                        } label: {
                            Text(memory ? "RAM" : "CPU").font(.system(size: 12, weight: .semibold)).offset(
                                x: memory ? 0 : 0.5
                            )
                            .foregroundColor(memory == byMemory ? .panelText : .panelMuted)
                            .padding(.horizontal, 14).frame(height: 25)
                            .background(
                                Color.primary.opacity(memory == byMemory ? 36.0 / 255 : 0),
                                in: RoundedRectangle(cornerRadius: 8, style: .circular))
                        }.accessibilityAddTraits(memory == byMemory ? .isSelected : [])
                    }
                }.buttonStyle(.plain).padding(3).background(
                    Color.primary.opacity(15.0 / 255), in: RoundedRectangle(cornerRadius: 10, style: .circular))
            }.frame(height: 30)
            if rows.isEmpty {
                Text("测量中…").font(.system(size: 13)).foregroundColor(.panelMuted).frame(
                    maxWidth: .infinity, maxHeight: .infinity)
            } else {
                ScrollView {
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: 330), spacing: 24)], spacing: 8) {
                        ForEach(rows.indices, id: \.self) { i in
                            let row = rows[i]
                            HStack {
                                Text(row.first("title", "name")).lineLimit(1)
                                if row["locked"].bool() { Image(systemName: "lock.fill").font(.caption) }
                                Spacer()
                                Text(String(format: "%.1f%%", row["cpu"].double ?? 0)).foregroundColor(.accentColor)
                                Text("\(row["memMb"].int()) MB").frame(width: 86, alignment: .trailing)
                            }.font(.subheadline.monospacedDigit()).padding(.vertical, 7)
                                .contentShape(Rectangle())
                                .onTapGesture { group = row["name"].string }
                                .accessibilityAddTraits(.isButton)
                        }
                    }
                }
            }
        }.sheet(isPresented: Binding(get: { !group.isEmpty }, set: { if !$0 { group = "" } })) {
            ProcessDetail(name: group, model: model, allowKill: allowKill)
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
                    HStack {
                        VStack(alignment: .leading) {
                            Text(row.first("session", "window", "args").or(name)).lineLimit(3)
                            Text("PID \(row["pid"].int())  ·  \(row["memMb"].int()) MB").font(.caption).foregroundStyle(
                                .secondary)
                        }
                        Spacer()
                        if allowKill && !data["locked"].bool() && !row["locked"].bool() && row["pid"].int() > 0 {
                            Button("结束", role: .destructive) { target = row["pid"].int() }.disabled(busy)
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
