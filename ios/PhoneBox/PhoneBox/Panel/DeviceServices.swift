import PhoneBoxKit
import SwiftUI

struct HomeService: View {
    let c: ServiceContext
    private let icons = [
        "light": "lightbulb.fill", "switch": "switch.2", "fan": "wind", "cover": "house.fill",
        "media_player": "play.tv", "lock": "lock.fill", "sensor": "thermometer", "vacuum": "circle.grid.cross",
        "automation": "gearshape", "binary_sensor": "waveform.path.ecg", "button": "hand.tap",
    ]
    @State private var pending = ""
    var body: some View {
        let items = c.o.homeItems
        ServicePage(c.o["title"].string.or("Home Assistant"), "house") {
            if !c.data.serviceError.isEmpty { Text(c.data.serviceError).foregroundColor(.orange) }
            if items.isEmpty { CardEmpty("请配置家庭设备") }
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 115))]) {
                ForEach(items.indices, id: \.self) { i in tile(items[i]) }
            }
        }.confirmationDialog(
            "确认切换门锁状态？", isPresented: Binding(get: { !pending.isEmpty }, set: { if !$0 { pending = "" } })
        ) {
            let id = pending
            Button("确认切换") { if !id.isEmpty { c.send("ha/toggle/" + id.encoded) } }
        }
    }
    private func tile(_ item: Value) -> some View {
        let id = item["id"].string
        let domain = String(id.prefix(while: { $0 != "." }))
        let entity = c.data["entities"].list.first { $0["id"] == item["id"] } ?? .null
        let state = entity["state"].string
        let on = ["on", "open", "playing", "unlocked", "home", "cleaning"].contains(state)
        let name = item["name"].string.or(entity["name"].string.or(id))
        let can = c.o.canToggle(entity)
        let label = VStack(alignment: .leading, spacing: 5) {
            HStack {
                if item["showIcon"].bool(true) {
                    if !item["icon"].string.isEmpty {
                        Text(item["icon"].string)
                    } else {
                        Image(systemName: icons[domain] ?? "house.fill")
                    }
                }
                Spacer()
                if can { Image(systemName: "hand.tap").font(.caption) }
            }
            if item["showName"].bool(true) { Text(name).lineLimit(1).font(.caption) }
            Text(state.or("不可用") + entity["unit"].string).font(.headline).minimumScaleFactor(0.6).lineLimit(1)
        }.padding(10).background(
            (on ? Color.accentColor : Color.secondary).opacity(on ? 0.22 : 0.10), in: RoundedRectangle(cornerRadius: 12)
        )
        return Group {
            if can {
                Button {
                    if domain == "lock" { pending = id } else { c.send("ha/toggle/" + id.encoded) }
                } label: {
                    label
                }.buttonStyle(.plain)
            } else {
                label
            }
        }.accessibilityLabel(name + " " + state)
    }
}

struct MQTTService: View {
    let c: ServiceContext
    @ObservedObject var push: PanelFeed
    private func value(_ key: String) -> Value {
        PanelRuntime.pushed(push.value["items"][key])
    }
    var body: some View {
        let actions = c.o.mqttActions(c.model.config)
        let state = c.data["state"].string
        ServicePage(c.o["title"].string.or("MQTT"), "antenna.radiowaves.left.and.right") {
            Label(joined(state, c.data.serviceError, moment(c.data["lastMessageAt"])), systemImage: "circle.fill")
                .foregroundColor(state == "connected" ? .green : .orange).font(.caption)
            ForEach(Array(c.o["keys"].names.prefix(32)), id: \.self) { k in
                let item = value(k)
                let text = item["value"].string.or(item["items"].names.joined(separator: ", ")).or(item.string)
                HStack {
                    DetailLine(item["title"].string.or(k), moment(push.value["items"][k]["at"]))
                    Text(text.or("—") + item["unit"].string).bold().foregroundColor(
                        Color(panelHex: item["color"].string, fallback: .primary))
                }
            }
            ForEach(actions.indices, id: \.self) { i in
                let a = actions[i]
                MQTTAction(c: c, action: a, current: value(a["stateKey"].string)).id(a["id"].string)
            }.disabled(state != "connected")
        }
    }
}
private struct MQTTAction: View {
    let c: ServiceContext
    let action, current: Value
    @State private var draft: Double?
    @State private var confirm = false
    var body: some View {
        let bounds = action["range"]
        let lo = bounds["min"].double ?? 0
        let hi = bounds["max"].double ?? 100
        let title = action["name"].string
        let slider = action["kind"].string == "slider"
        let value = min(hi, max(lo, draft ?? current["value"].double ?? lo))
        let on = ["on", "true", "1", "yes"].contains(current["value"].string.lowercased())
        VStack(alignment: .leading) {
            if slider && hi > lo {
                DetailLine(title, String(format: "%g", value))
                Slider(
                    value: Binding(get: { value }, set: { draft = $0 }), in: lo...hi,
                    step: max(0.000001, bounds["step"].double ?? 1)
                ).accessibilityLabel(title).reservesPanelDrag()
            }
            Button {
                if action["askFirst"].bool(true) { confirm = true } else { send(slider ? value : nil) }
            } label: {
                Label(
                    slider ? "发送" : title,
                    systemImage: action["kind"].string == "toggle"
                        ? (on ? "checkmark.circle.fill" : "circle") : "paperplane")
            }.disabled(slider && (draft == nil || hi <= lo))
        }.confirmationDialog("发送 " + title + "？", isPresented: $confirm) {
            Button(slider ? "发送 \(value.formatted())" : "确认发送") { send(slider ? value : nil) }
        }
    }
    private func send(_ value: Double?) {
        let suffix = value.map { "&value=" + String($0).encoded } ?? ""
        c.send("mqtt/action/" + action["id"].string.encoded + "?" + c.widget + suffix)
        draft = nil
    }
}

struct PrinterService: View {
    let c: ServiceContext
    var body: some View {
        let name = c.o["printer"].string.trimmingCharacters(in: .whitespacesAndNewlines)
        let printers = c.data["printers"].list.filter {
            name.isEmpty || $0["name"].string.lowercased() == name.lowercased()
        }
        ServicePage(["bambu": "Bambu Lab", "klipper": "Klipper", "octoprint": "OctoPrint"][c.type] ?? "打印机", "printer")
        {
            ServiceRows(printers, "未找到打印机") { p in
                let job = p["job"]
                let active = p["state"].string == "connected"
                let status = job["status"].string.lowercased()
                let running = ["running", "printing"].contains(status)
                HStack {
                    DetailLine(
                        p["name"].string,
                        joined(active ? status : p["state"].string, p.serviceError, moment(p["updated"])))
                    if active && job["percent"] != .null {
                        Text("\(job["percent"].int())%").font(.title.bold().monospacedDigit())
                    }
                }
                if active {
                    if job["percent"] != .null { ProgressView(value: job.percent("percent")) }
                    if c.o["file"].bool(true) && !job["file"].string.isEmpty { Text(job["file"].string).lineLimit(2) }
                    if !job.serviceError.isEmpty { Text(job.serviceError).foregroundColor(.orange) }
                    if job["errorCode"].int() != 0 { Text("错误 \(job["errorCode"].string)").foregroundColor(.red) }
                    HStack {
                        if job["layers"].int() > 0 { Text("层 \(job["layer"].int()) / \(job["layers"].int())") }
                        Spacer()
                        if let sec = job["remainingSec"].double ?? job["remainingMin"].double.map({ $0 * 60 }) {
                            TimelineView(.periodic(from: .now, by: 1)) { clock in
                                let at = job["remainingAt"].double.map { $0 / 1000 } ?? c.stamp.timeIntervalSince1970
                                let delta = running ? max(0, clock.date.timeIntervalSince1970 - at) : 0
                                Text("剩余 " + elapsed(sec - delta)).monospacedDigit()
                            }
                        }
                    }.font(.caption)
                    if c.o["temps"].bool(true) { temperatures(job) }
                    if c.type == "bambu" && !name.isEmpty && ["live", "snapshot"].contains(c.o["camera"].string) {
                        CameraFrame(c: c, printer: p["name"].string).frame(height: 168)
                    }
                }
            }
        }
    }
    private func temperatures(_ job: Value) -> some View {
        LazyVGrid(columns: [GridItem(.adaptive(minimum: 96))], alignment: .leading) {
            ForEach(["nozzle", "bed", "chamber"], id: \.self) { key in
                if job[key].double != nil {
                    temp(["nozzle": "喷嘴", "bed": "热床", "chamber": "腔体"][key] ?? key, job[key], job[key + "Target"])
                }
            }
            ForEach(job["tools"].list.indices, id: \.self) { i in
                let tool = job["tools"].list[i]
                HStack(spacing: 4) {
                    Circle().fill(Color(panelHex: tool["color"].string)).frame(width: 10, height: 10).overlay(
                        Circle().stroke(Color.primary.opacity(0.4)))
                    temp(joined("T\(tool["index"].int(i))", tool["material"].string), tool["temp"], tool["target"])
                }.padding(3).background(
                    Color.accentColor.opacity(tool["active"].bool() ? 0.16 : 0), in: RoundedRectangle(cornerRadius: 6))
            }
        }
    }
    private func temp(_ title: String, _ v: Value, _ goal: Value) -> some View {
        DetailLine(title, "\(v.int())°" + (goal.int() > 0 ? " / \(goal.int())°" : ""))
    }
}

struct MonitorService: View {
    let c: ServiceContext
    @ObservedObject var battery: PanelFeed
    @State private var pending: String?
    var body: some View {
        switch c.type {
        case "docker": docker
        case "websites": sites
        case "batteries": batteries
        default: models
        }
    }
    private var docker: some View {
        let f = c.o["filter"].string.lowercased()
        let rows = c.snapshot["containers"].list.filter { item in
            (f.isEmpty || item["name"].string.lowercased().contains(f)
                || item["project"].string.lowercased().contains(f))
                && (c.o["stopped"].bool(true) || item["state"].string == "running")
        }
        let running = rows.filter { $0["state"].string == "running" }.count
        return ServicePage(c.o["title"].string.or("Docker") + " · \(running)/\(rows.count) 运行中", "shippingbox") {
            ServiceRows(rows, c.snapshot.serviceError.or("没有匹配的容器")) { item in
                let on = item["state"].string == "running"
                HStack {
                    Circle().fill(!on ? Color.secondary : item["health"].string == "unhealthy" ? .orange : .green)
                        .frame(width: 10, height: 10)
                    DetailLine(item["name"].string, joined(item["project"].string, item["image"].string))
                    if c.o["control"].bool() && c.data["control"].bool() {
                        Menu("管理") {
                            ForEach(on ? ["restart", "stop"] : ["start"], id: \.self) { verb in
                                Button(["start": "启动", "stop": "停止", "restart": "重启"][verb] ?? verb) {
                                    pending = "docker/" + item["id"].string.encoded + "/" + verb
                                }
                            }
                        }
                    }
                }
                Text(joined(item["status"].string, item["health"].string)).foregroundStyle(.secondary).font(.caption)
                if on {
                    HStack {
                        if let cpu = item["cpu"].double {
                            Text(String(format: "CPU %.1f%%", cpu))
                            ProgressView(value: min(1, max(0, cpu / 100)))
                        }
                        Text(item["mem"].string)
                    }.font(.caption.monospacedDigit())
                }
            }
        }.confirmationDialog(
            "确认执行容器操作？", isPresented: Binding(get: { pending != nil }, set: { if !$0 { pending = nil } })
        ) {
            if let pending { Button("确认") { c.send(pending) } }
        }
    }
    private var sites: some View {
        let all = c.data["sites"].list
        let keys = c.o["sites"].names.map { $0.lowercased() }
        let ids = Set(all.map { $0["id"].string.lowercased() })
        let shown = all.filter { item in
            keys.isEmpty || keys.contains(item["id"].string.lowercased())
                || keys.contains(where: { !ids.contains($0) && item["name"].string.lowercased() == $0 })
        }
        let down = shown.filter { $0["state"].string == "down" }.count
        let hide = c.o["autoHide"].bool() && !shown.isEmpty && shown.allSatisfy { $0["state"].string == "up" }
        return ServicePage("网站 · \(down) 个异常", "globe") {
            ServiceRows(shown, "没有匹配的站点") { site in
                let up = site["state"].string == "up"
                HStack {
                    Image(systemName: up ? "checkmark.circle.fill" : "exclamationmark.triangle.fill").foregroundColor(
                        up ? .green : .orange)
                    DetailLine(
                        site["name"].string,
                        joined(site["state"].string, site["code"].string, site.serviceError, moment(site["checked"])))
                    if c.o["times"].bool(true), site["ms"].double != nil {
                        Text("\(site["ms"].int()) ms").monospacedDigit()
                    }
                }
            }
        }.preference(key: HiddenPanelCards.self, value: hide ? [c.widgetID] : [])
    }
    private var batteries: some View {
        var devices = c.data["devices"].list
        if c.o["phone"].bool(true) && battery.value != .null {
            devices.insert(
                .object([
                    "name": .text(UIDevice.current.model), "level": battery.value["level"],
                    "charging": battery.value["plugged"], "kind": .text("phone"),
                ]), at: 0)
        }
        return ServicePage(c.o["title"].string.or("电池"), "battery.100") {
            ServiceRows(devices, "没有可用电量信息") { device in
                let icons = [
                    "mouse": "computermouse", "keyboard": "keyboard", "headphones": "headphones",
                    "controller": "gamecontroller", "phone": "ipad", "laptop": "laptopcomputer", "pen": "pencil",
                ]
                let charge = device["charging"].bool()
                let low = device["level"].int() <= c.o["low"].int(20)
                HStack {
                    Label(device["name"].string, systemImage: icons[device["kind"].string] ?? "battery.50")
                    Spacer()
                    if charge { Image(systemName: "bolt.fill").foregroundColor(.green) }
                    Text(device["level"].string.or("—") + "%").bold()
                }
                ProgressView(value: device.percent("level")).tint(charge ? .green : low ? .red : .accentColor)
            }
        }
    }
    private var models: some View {
        let d = c.data
        return ServicePage(joined("llama-swap", d["version"].string), "cpu") {
            if !d["connected"].bool() {
                CardEmpty(d.serviceError.or("模型服务未连接"))
            } else {
                Text("\(d["inflight"].int()) 个请求处理中").font(.title2.bold())
                ForEach(d["loadedModels"].names, id: \.self) { model in
                    Label(model, systemImage: "checkmark.circle").foregroundColor(.accentColor)
                }
                TimelineView(.periodic(from: .now, by: 1)) { clock in
                    ForEach(d["inflightRequests"].list.indices, id: \.self) { i in
                        let r = d["inflightRequests"].list[i]
                        InfoRow(
                            r.first("model", "id"),
                            value: elapsed((r["elapsedMs"].double ?? 0) / 1000 + clock.date.timeIntervalSince(c.stamp)))
                    }
                }
                InfoRow("今日请求", value: d["todayRequests"].string.or("—"))
                InfoRow("输入 / 输出", value: d["todayInputTokens"].string + " / " + d["todayOutputTokens"].string)
                InfoRow("生成速度", value: d["genTps"].string.or("—") + " tok/s")
                if !d["lastRequestAt"].string.isEmpty { DetailLine("最近请求", d["lastRequestAt"].string) }
            }
        }
    }
}
