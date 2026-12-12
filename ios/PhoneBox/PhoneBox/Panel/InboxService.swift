import PhoneBoxKit
import SwiftUI

struct InboxService: View {
    let c: ServiceContext
    @Environment(\.dinggaoStage) private var stage
    private var d: Value { c.data }
    private var s: Value { c.snapshot }
    private var o: Value { c.o }
    private let labels: [String: Color] = [
        "green": .green, "red": .red, "orange": .orange, "purple": .purple, "blue": .blue, "sky": .cyan,
        "yellow": .yellow, "black": .primary, "pink": .pink, "lime": .mint,
    ]
    var body: some View {
        switch c.type {
        case "mail": mail
        case "slack": slack
        case "trello": trello
        case "gitea": gitea
        case "github-stars": stars
        default: feeds
        }
    }
    private var mail: some View {
        let accounts = d["accounts"].matching("name", filter: o["accounts"])
        let count = accounts.filter { $0["state"].string == "ok" }.reduce(0) { $0 + $1["unread"].int() }
        return ServicePage("邮件 · \(count) 封未读", "envelope.badge") {
            ServiceRows(accounts, "未找到邮箱账户") { a in
                let ok = a["state"].string == "ok"
                HStack {
                    Image(systemName: ok ? "tray.full" : "exclamationmark.triangle").foregroundColor(
                        ok ? .accentColor : .orange)
                    DetailLine(a["name"].string, joined(a.serviceError, moment(a["checked"])))
                    Text(ok ? a["unread"].string : a["state"].string).bold().monospacedDigit()
                }
                if o["folders"].bool(true) {
                    ForEach(a["folders"].list.indices, id: \.self) { i in
                        let f = a["folders"].list[i]
                        HStack {
                            Label(f["name"].string, systemImage: "folder")
                            Spacer()
                            Text(f["unread"].string.or(f.serviceError))
                        }
                        .padding(.leading, 21).font(.caption).foregroundColor(
                            f["unread"].int() > 0 ? .primary : .secondary)
                    }
                }
            }
        }
    }
    private var slack: some View {
        ServicePage("Slack · \(s["count"].int())\(s["capped"].bool() ? "+":"")", "at") {
            HStack {
                Text(joined(s.serviceError, moment(s["updated"]))).font(.caption).foregroundStyle(.secondary)
                Spacer()
                Button("刷新") { c.send("slack/refresh") }
            }
            if s["updated"].int() <= 0 {
                CardEmpty(s.serviceError.or("尚未获取 Slack 消息"))
            } else {
                TimelineView(.periodic(from: .now, by: 30)) { clock in
                    ServiceRows(s["items"].list, "暂无新消息") { m in
                        HStack(alignment: .top) {
                            Image(systemName: m["kind"].string == "dm" ? "envelope" : "at").foregroundColor(
                                .accentColor)
                            let whereText = m["sender"] == m["conversation"] ? "" : m["conversation"].string
                            DetailLine(
                                joined(m["sender"].string, whereText),
                                s.visibleSlackText(m, options: o, now: clock.date))
                            Text(moment(m["at"])).font(.caption).foregroundStyle(.secondary)
                        }
                    }
                }
            }
        }
    }
    private var trello: some View {
        let cards = s["cards"].shownCards(options: o)
        return ServicePage("Trello · \(cards.count)", "rectangle.split.3x1") {
            if !s.serviceError.isEmpty { Text(s.serviceError).foregroundColor(.orange) }
            ServiceRows(cards, "暂无匹配卡片") { card in
                let late =
                    !card["done"].bool() && (card["due"].double ?? .infinity) < Date().timeIntervalSince1970 * 1000
                HStack {
                    Image(
                        systemName: card["done"].bool()
                            ? "checkmark.circle.fill" : late ? "exclamationmark.circle.fill" : "circle"
                    )
                    .foregroundColor(late ? .orange : .accentColor)
                    DetailLine(card["name"].string, joined(card["board"].string, card["list"].string))
                    if c.o["open"].bool() && d["canOpen"].bool() {
                        Button("打开") {
                            c.send(
                                "trello/open?id=" + card["id"].string.encoded + "&page=" + c.page.encoded + "&widget="
                                    + c.widgetID.encoded)
                        }
                    }
                }
                HStack {
                    ForEach(Array(card["labels"].list.prefix(4).indices), id: \.self) { i in
                        let label = card["labels"].list[i]
                        HStack(spacing: 3) {
                            Circle().fill(labels[label["color"].string] ?? .secondary).frame(width: 8, height: 8)
                            Text(label["name"].string).lineLimit(1)
                        }
                    }
                    Spacer()
                    Text((late ? "逾期 " : "") + moment(card["due"])).foregroundColor(late ? .orange : .secondary)
                }.font(.caption)
            }
        }
    }
    private var gitea: some View {
        ServicePage(joined("Gitea", s["user"].string), "arrow.triangle.branch") {
            if !s.serviceError.isEmpty { Text(s.serviceError).foregroundColor(.orange) }
            if o["notifications"].bool() {
                Text("通知 \(s["notifications"].int())").font(.caption.bold()).foregroundColor(.accentColor)
                ServiceRows(s["notificationItems"].list, "暂无通知") { item in
                    DetailLine(
                        item["title"].string, joined(item["repo"].string, item["type"].string, moment(item["updated"])))
                }
            }
            ForEach(["reviewRequests", "myPrs"], id: \.self) { key in
                Text(key == "myPrs" ? "我的 PR" : "待我评审").font(.caption.bold()).foregroundColor(.accentColor)
                ServiceRows(s[key].list, "暂无请求") { pr in
                    HStack {
                        DetailLine(
                            (pr["draft"].bool() ? "草稿 · " : "") + pr["title"].string,
                            joined(
                                pr["repo"].string + " #" + pr["number"].string, pr["author"].string,
                                moment(pr["updated"])))
                        let ci = pr["ci"].string.uppercased()
                        if !ci.isEmpty {
                            Text(ci).font(.caption2).foregroundColor(
                                ci == "SUCCESS" ? .green : ci == "FAILURE" ? .red : .orange)
                        }
                    }
                }
            }
        }
    }
    private var stars: some View {
        let wanted = o["repos"].names.map { name in
            name.lowercased().replacingOccurrences(
                of: #"^(https?://)?github\.com/|\.git/?$|/$"#, with: "", options: .regularExpression)
        }
        let list =
            wanted.isEmpty
            ? d["repos"].list
            : wanted.map { name in
                d["repos"].list.first { $0["repo"].string.lowercased() == name } ?? .object(["repo": .text(name)])
            }
        return ServicePage("GitHub Stars", "star.fill") {
            ServiceRows(list, "请在电脑上选择仓库") { r in
                HStack {
                    DetailLine(r["repo"].string, joined(moment(r["updated"]), r.serviceError))
                    Text(r["stars"].string.or("—")).font(.title2.bold().monospacedDigit()).foregroundColor(stage.warning)
                }
                if o["changes"].bool(true) {
                    HStack {
                        change("今天", r["today"])
                        Spacer()
                        change("近 \(r["weekDays"].int(7)) 天", r["week"])
                    }.font(.caption.monospacedDigit())
                }
            }
        }
    }
    @ViewBuilder private func change(_ title: String, _ n: Value) -> some View {
        if n.double != nil {
            Text("\(title) \(n.int()>0 ? "+":"")\(n.int())").foregroundColor(n.int() < 0 ? .orange : .green)
        }
    }
    private var feeds: some View {
        let list = d["items"].list.filter { item in
            (o["feed"].string.isEmpty || item["source"].string.lowercased() == o["feed"].string.lowercased())
                && (o["category"].string.isEmpty
                    || item["category"].string.lowercased() == o["category"].string.lowercased())
        }
        return ServicePage(o["title"].string.or("订阅") + " · \(list.count)", "dot.radiowaves.left.and.right") {
            if !d["errors"].list.isEmpty { Text("\(d["errors"].list.count) 个订阅源更新失败").foregroundColor(.orange) }
            ServiceRows(Array(list.prefix(60)), "暂无文章") { row in
                HStack {
                    let read = c.model.readArticles.contains(row["id"].string)
                    if read {
                        Image(systemName: "checkmark.circle").accessibilityLabel("已读").foregroundColor(.secondary)
                    }
                    VStack(alignment: .leading) {
                        Text(row["title"].string).lineLimit(max(1, min(3, o["lines"].int(1)))).font(
                            read ? .body : .headline
                        ).foregroundColor(read ? .secondary : .primary)
                        Text(
                            joined(
                                o["showSource"].bool(true) ? row["source"].string : "",
                                o["showTime"].bool(true) ? moment(row["published"]) : "")
                        ).font(.caption).foregroundStyle(.secondary)
                    }
                    Spacer()
                    if !row["id"].string.isEmpty && row["openable"].bool() && d["canOpen"].bool() && o["open"].bool() {
                        Button {
                            c.send("feeds/open?id=" + row["id"].string.encoded)
                        } label: {
                            Image(systemName: "desktopcomputer")
                        }.accessibilityLabel("在电脑打开")
                    }
                }
            }
        }
    }
}
