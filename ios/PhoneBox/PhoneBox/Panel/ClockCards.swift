import PhoneBoxKit
import SwiftUI

struct ClockCard: View {
    let model: PanelModel
    let options: Value
    let type: String

    @Environment(\.dinggaoStage) private var stage
    @Environment(\.panelReadingWidth) private var readingWidth
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private func formatted(_ date: Date, format: String, zone: String = "") -> String {
        let f = DateFormatter()
        if let tz = TimeZone(identifier: zone) { f.timeZone = tz }
        if type == "clock" { f.locale = Locale(identifier: "zh_CN") }
        f.dateFormat = format
        return f.string(from: date)
    }

    var body: some View {
        let seconds = model.display["showSeconds"].bool(true)
        let h12 = model.display["hour12"].bool()
        let format = (h12 ? "h:mm" : "HH:mm") + (seconds ? ":ss" : "") + (h12 ? " a" : "")
        if type == "clock" {
            if let width = readingWidth {
                // Size the drum from its aspect ratio. Text outside it determines its own height.
                digital(CGSize(width: width, height: width))
            } else {
                GeometryReader { geo in digital(geo.size) }
            }
        } else {
            GeometryReader { geo in
                VStack(alignment: .leading, spacing: 6) {
                    TimelineView(.periodic(from: .now, by: seconds || type == "analog" ? 1 : 60)) { context in
                        let now = context.date
                        if type == "analog" {
                            analog(now)
                        } else if type == "worldclock" {
                            let zones = options["zones"].list
                            ScrollView {
                                ForEach(zones.indices, id: \.self) { i in
                                    let parts = zones[i].string.components(separatedBy: "=")
                                    let zone = zones[i].first("zone", "tz", "id").or(parts.last ?? "")
                                    InfoRow(
                                        zones[i].first("label", "name").or(parts.first ?? zone),
                                        value: formatted(now, format: format, zone: zone))
                                }
                            }
                        } else {
                            VStack(alignment: .leading, spacing: 4) {
                                Spacer(minLength: 0)
                                Text(type == "wordclock" ? words(now) : formatted(now, format: format)).font(
                                    .system(
                                        size: min(geo.size.width * 0.29, geo.size.height * 0.63), weight: .light,
                                        design: .rounded)
                                )
                                .monospacedDigit().lineLimit(1).minimumScaleFactor(0.25)
                                if options["date"].bool(true) {
                                    Text(now, format: .dateTime.weekday(.wide).month(.wide).day())
                                        .font(.system(size: max(13, min(25, geo.size.height * 0.12)), weight: .medium))
                                        .foregroundStyle(.secondary).lineLimit(1).minimumScaleFactor(0.6)
                                }
                                Spacer(minLength: 0)
                            }
                        }
                    }
                }
            }
        }
    }

    private func digital(_ size: CGSize) -> some View {
        let showStatus = options["status"].bool(true)
        let showDate = options["date"].bool(true)
        let showWeather = options["weather"].bool(true)
        let centered = options["align"].string == "center"
        let showSeconds = model.display["showSeconds"].bool(true)
        let h12 = model.display["hour12"].bool()
        let suppressShadow = model.display["noShadows"].bool()

        let hPad = min(14, max(4, size.width * 0.025))
        let vPad = min(12, max(4, size.height * 0.025))
        let innerW = max(120, size.width - hPad * 2)
        let innerH = max(80, size.height - vPad * 2)

        let statusReserve: CGFloat = showStatus ? 36 : 0
        let dateReserve: CGFloat = showDate ? 28 : 0
        let weatherReserve: CGFloat = showWeather ? (innerH >= 250 ? 84 : 62) : 0
        let sectionCount = (showStatus ? 1 : 0) + (showDate ? 1 : 0) + (showWeather ? 1 : 0)
        let spacingBudget = CGFloat(sectionCount) * (innerH >= 280 ? 12 : 6)

        let maxDrumH = readingWidth == nil
            ? max(58, innerH - statusReserve - dateReserve - weatherReserve - spacingBudget)
            : min(160, innerW / (showSeconds ? 3.05 : 2.15))
        let aspect: CGFloat = showSeconds ? 3.05 : 2.15
        let maxAspect: CGFloat = showSeconds ? 3.60 : 2.55
        let drumW = min(innerW, maxDrumH * maxAspect)
        let drumH = min(maxDrumH, max(62, drumW / aspect))
        let dateSize = min(18, max(12.5, drumH * 0.12))

        return VStack(alignment: centered ? .center : .leading, spacing: 0) {
            if showStatus {
                ClockStatus(
                    model: model,
                    options: options,
                    feed: model.feed("quotas"),
                    work: model.feed("work"),
                    battery: model.feed("battery")
                )
            }

            Spacer(minLength: innerH >= 240 ? 10 : 4)

            TimelineView(.periodic(from: .now, by: 1)) { context in
                let now = context.date
                let comps = Calendar.current.dateComponents([.hour, .minute, .second], from: now)
                VStack(alignment: centered ? .center : .leading, spacing: min(12, max(6, drumH * 0.08))) {
                    DinggaoDrumClockView(
                        hour: comps.hour ?? 0,
                        minute: comps.minute ?? 0,
                        second: comps.second ?? 0,
                        timestamp: now.timeIntervalSince1970,
                        showSeconds: showSeconds,
                        hour12: h12,
                        meridiem: h12 ? formatted(now, format: "a") : "",
                        stage: stage,
                        reduceMotion: reduceMotion,
                        suppressShadow: suppressShadow
                    )
                    .frame(width: drumW, height: drumH)
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel(Text(now, style: .time))

                    if showDate {
                        HStack(spacing: 8) {
                            Text(formatted(now, format: "M月d日 EEEE"))
                                .font(readingWidth == nil ? .system(size: dateSize, weight: .medium) : .subheadline.weight(.medium))
                                .monospacedDigit()
                                .foregroundColor(stage.inkSecondary)
                        }
                        .padding(.leading, centered ? 0 : 4)
                    }
                }
            }

            Spacer(minLength: innerH >= 240 ? 10 : 4)

            if showWeather {
                WeatherCard(
                    feed: model.feed("weather"),
                    settings: model.config["weather"],
                    type: "clock",
                    availableWidth: innerW
                )
            }
        }
        .padding(.horizontal, hPad)
        .padding(.vertical, vPad)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: centered ? .center : .leading)
    }
    private func words(_ date: Date) -> String {
        let spell = NumberFormatter()
        spell.numberStyle = .spellOut
        let hour = Calendar.current.component(.hour, from: date)
        let minute = Calendar.current.component(.minute, from: date)
        return [hour, minute].compactMap { spell.string(from: NSNumber(value: $0)) }.joined(separator: " ")
    }

    private func analog(_ date: Date) -> some View {
        Canvas { ctx, size in
            let r = min(size.width, size.height) / 2
            ctx.translateBy(x: size.width / 2, y: size.height / 2)
            for n in 0..<60 {
                let major = n % 5 == 0
                let rect = CGRect(x: -1, y: -r, width: 2, height: r * (major ? 0.11 : 0.045))
                ctx.fill(Path(rect), with: .color(.primary.opacity(major ? 0.85 : 0.3)))
                ctx.rotate(by: .degrees(6))
            }
            let time = Calendar.current.dateComponents([.hour, .minute, .second], from: date)
            let minute = Double(time.minute ?? 0) + Double(time.second ?? 0) / 60
            let angles = [Double(time.hour ?? 0) * 30 + minute / 2, minute * 6, Double(time.second ?? 0) * 6]
            for (i, angle) in angles.enumerated() {
                ctx.rotate(by: .degrees(angle))
                let w = r * [0.055, 0.035, 0.018][i]
                let len = r * [0.54, 0.8, 0.87][i]
                ctx.fill(
                    Path(roundedRect: CGRect(x: -w / 2, y: -len, width: w, height: len + r * 0.1), cornerRadius: w / 2),
                    with: .color(i == 2 ? .orange : .primary))
                ctx.rotate(by: .degrees(-angle))
            }
        }.accessibilityLabel(Text(date, style: .time))
    }
}

private struct ClockStatus: View {
    @ObservedObject var model: PanelModel
    let options: Value
    @ObservedObject var feed: PanelFeed
    @ObservedObject var work: PanelFeed
    @ObservedObject var battery: PanelFeed

    var body: some View {
        let filter = options["providers"] == .null ? model.config["codexBar"]["providers"] : options["providers"]
        let ids = filter.list.map(\.string)
        let quotas: [DinggaoStatusQuota] = feed.value["providers"].list.compactMap { p in
            let id = p["id"].string
            guard !p["limits"].list.isEmpty,
                filter == .null || ids.contains(id) || ids.contains(String(id.prefix { $0 != "@" })),
                let percent = p["limits"].list.first?["percent"].double
            else { return nil }
            return DinggaoStatusQuota(id: id, name: p["name"].string, percent: percent)
        }
        let waiting = work.value["sessions"].list.filter { $0["status"].string == "waiting" }.count
        let phase: DinggaoConnectionPhase =
            model.connection == "离线" ? .offline : (model.connection == "连接中" ? .syncing : .online)
        let hostLabel =
            model.connection == "离线"
            ? "电脑未连接"
            : (model.connection == "连接中" ? "连接中" : model.computers[0].name)
        let batteryLevel = battery.value["level"].double.map { Int($0.rounded()) }
        let batteryPlugged = battery.value["plugged"].bool()

        DinggaoStatusPill(
            phase: phase,
            hostLabel: hostLabel,
            batteryLevel: batteryLevel,
            batteryPlugged: batteryPlugged,
            quotas: quotas,
            waitingCount: waiting,
            suppressShadow: model.display["noShadows"].bool()
        )
    }
}

struct BatteryLabel: View {
    @ObservedObject var feed: PanelFeed
    var body: some View {
        if let n = feed.value["level"].double {
            Label("\(Int(n))%", systemImage: feed.value["plugged"].bool() ? "battery.100.bolt" : "battery.75")
        }
    }
}

struct WeatherCard: View {
    @ObservedObject var feed: PanelFeed
    let settings: Value
    let type: String
    var options: Value = .null
    var availableWidth: CGFloat = 0

    @Environment(\.dinggaoStage) private var stage
    @Environment(\.panelReadingWidth) private var readingWidth

    private func symbol(_ code: Int, day: Bool = true) -> String {
        switch code {
        case 0: return day ? "sun.max.fill" : "moon.fill"
        case 1, 2: return day ? "cloud.sun.fill" : "cloud.moon.fill"
        case 3: return "cloud.fill"
        case 45, 48: return "cloud.fog.fill"
        case 71...77, 85, 86: return "snowflake"
        case 95...99: return "cloud.bolt.rain.fill"
        default: return "cloud.rain.fill"
        }
    }
    private func degrees(_ value: Value) -> String {
        guard let c = value.double else { return "—" }
        return String(format: "%.0f°", floor((settings["unit"].string == "fahrenheit" ? c * 1.8 + 32 : c) + 0.5))
    }
    var body: some View {
        let current = feed.value["current"]
        let daily = feed.value["daily"]
        let compact = type == "clock"
        if type == "forecast" {
            if readingWidth != nil {
                let daily = options["mode"].string == "daily"
                let rows = PanelRuntime.forecast(feed.value, daily: daily, capacity: daily ? 7 : 12)
                VStack(alignment: .leading, spacing: 12) {
                    Text(joined(daily ? "预报" : "未来几小时", settings["city"].string)).font(.headline)
                    if rows.isEmpty { CardEmpty("暂无预报数据", "cloud") }
                    ForEach(rows.indices, id: \.self) { i in
                        let row = rows[i]
                        let time = daily ? dayName(row.time, i) : (i == 0 ? "现在" : String(row.time.dropFirst(11).prefix(5)))
                        let low = daily && row.low.double != nil ? degrees(row.low) : ""
                        let rain = row.rain.map { $0 >= 20 ? "降水 \($0.formatted())%" : "" } ?? ""
                        HStack {
                            if let code = row.code { weatherIcon(code, day: row.day).frame(width: 24, height: 24) }
                            Text(joined(time, degrees(row.high), low, rain)).font(.callout).monospacedDigit()
                        }
                    }
                }.padding(16)
            } else {
                forecast
            }
        } else if compact {
            compactDinggaoWeather(current: current, daily: daily)
        } else {
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 8) {
                    Image(
                        systemName: current == .null
                            ? "cloud" : symbol(current["weather_code"].int(), day: current["is_day"].int() == 1)
                    )
                    .symbolRenderingMode(.multicolor)
                    Text(degrees(current["temperature_2m"])).bold()
                    Text(settings["city"].string).foregroundStyle(.secondary)
                    Spacer(minLength: 0)
                }.font(compact ? .headline : .title2).lineLimit(1).minimumScaleFactor(0.6)
                if options["humidity"].bool(), let h = current["relative_humidity_2m"].double {
                    Label("湿度 " + h.formatted() + "%", systemImage: "drop.fill").font(.caption)
                }
                if type == "sun" {
                    Label(String(daily["sunrise"].list.first?.string.suffix(5) ?? "—"), systemImage: "sunrise.fill")
                    Label(String(daily["sunset"].list.first?.string.suffix(5) ?? "—"), systemImage: "sunset.fill")
                } else if !compact {
                    HStack {
                        if let low = daily["temperature_2m_min"].list.first { Text("最低 " + degrees(low)) }
                        if let high = daily["temperature_2m_max"].list.first { Text("最高 " + degrees(high)) }
                    }
                }
            }
        }
    }

    private func compactDinggaoWeather(current: Value, daily: Value) -> some View {
        let code = current["weather_code"].int()
        let isDay = current["is_day"].int(1) == 1
        let hi = daily["temperature_2m_max"].list.first ?? .null
        let lo = daily["temperature_2m_min"].list.first ?? .null
        let feels = current["apparent_temperature"]
        let sunrise = daily["sunrise"].list.first?.string ?? ""
        let sunset = daily["sunset"].list.first?.string ?? ""
        let conditionLine = joined(current == .null ? "" : description(code), settings["city"].string)
        let rangeLine = joined(
            [hi.double == nil ? nil : "↑" + degrees(hi), lo.double == nil ? nil : "↓" + degrees(lo)]
                .compactMap { $0 }.joined(separator: " "),
            feels.double == nil ? "" : "体感 " + degrees(feels)
        )

        return VStack(alignment: .leading, spacing: 10) {
            DinggaoVernierDivider()

            if readingWidth != nil {
                HStack(spacing: 10) {
                    weatherIcon(code, day: isDay).frame(width: 32, height: 32)
                    Text(degrees(current["temperature_2m"]))
                        .font(.system(.largeTitle, design: .monospaced).weight(.medium))
                }
                Text(conditionLine.or("暂无天气")).font(.body)
                if !rangeLine.isEmpty {
                    Text(rangeLine).font(.callout).monospacedDigit().foregroundColor(stage.inkSecondary)
                }
                solarArc(sunrise, sunset, width: availableWidth)
            } else {
                HStack(alignment: .center, spacing: 12) {
                    HStack(spacing: 10) {
                        weatherIcon(code, day: isDay)
                            .foregroundColor(stage.inkPrimary)
                            .frame(width: 30, height: 30)

                        Text(degrees(current["temperature_2m"]))
                            .font(.system(size: 32, weight: .medium, design: .monospaced))
                            .monospacedDigit()
                            .foregroundColor(stage.inkPrimary)

                        VStack(alignment: .leading, spacing: 2) {
                            Text(conditionLine.or("暂无天气"))
                                .font(.system(size: 14, weight: .medium))
                                .foregroundColor(stage.inkPrimary)
                            if !rangeLine.isEmpty {
                                Text(rangeLine)
                                    .font(.system(size: 12, weight: .regular))
                                    .monospacedDigit()
                                    .foregroundColor(stage.inkSecondary)
                            }
                        }
                        .lineLimit(1)
                        .minimumScaleFactor(0.8)
                    }

                    Spacer(minLength: 8)

                    if availableWidth == 0 || availableWidth >= 330 {
                        solarArc(sunrise, sunset, width: min(126, max(96, availableWidth * 0.27)))
                    }
                }
            }
        }
        .accessibilityElement(children: .combine)
    }
    private func solarArc(_ sunrise: String, _ sunset: String, width: CGFloat) -> some View {
        TimelineView(.periodic(from: .now, by: 60)) { clock in
            if let solar = PanelSolarArc.compute(
                sunriseISO: sunrise, sunsetISO: sunset, now: clock.date
            ) {
                DinggaoMicroSolarArc(solar: solar)
                    .frame(width: width)
            }
        }
    }

    @ViewBuilder private func weatherIcon(_ code: Int, day: Bool) -> some View {
        let light = [51, 53, 61, 80].contains(code)
        if light || [55, 56, 57, 63, 65, 66, 67, 81].contains(code) {
            Canvas { ctx, size in
                ctx.scaleBy(x: size.width / 24, y: size.height / 24)
                var path = Path()
                func line(_ x: CGFloat, _ y: CGFloat, _ dx: CGFloat, _ dy: CGFloat) {
                    path.move(to: CGPoint(x: x, y: y))
                    path.addLine(to: CGPoint(x: x + dx, y: y + dy))
                }
                func arc(_ x: CGFloat, _ y: CGFloat, _ r: CGFloat, _ from: Double, _ to: Double) {
                    path.move(to: CGPoint(x: x + r * cos(from * .pi / 180), y: y + r * sin(from * .pi / 180)))
                    path.addArc(
                        center: CGPoint(x: x, y: y), radius: r, startAngle: .degrees(from), endAngle: .degrees(to),
                        clockwise: false)
                }
                if light {
                    line(12, 2, 0, 2)
                    line(4.93, 4.93, 1.41, 1.41)
                    line(20, 12, 2, 0)
                    line(19.07, 4.93, -1.41, 1.41)
                    arc(12, 12, 4, 240, 369)
                    arc(7, 17, 5, 143, 348.5)
                    line(11.9, 16, 1.1, 0)
                    arc(13, 19, 3, -90, 48)
                    line(11, 20, 0, 2)
                    line(7, 19, 0, 2)
                } else {
                    arc(9, 10, 7, 135.6, 343.4)
                    line(15.71, 8, 1.79, 0)
                    arc(17.5, 12.5, 4.5, -90, 56.25)
                    line(16, 14, 0, 6)
                    line(8, 14, 0, 6)
                    line(12, 16, 0, 6)
                }
                ctx.stroke(
                    path, with: .color(stage.inkPrimary), style: StrokeStyle(lineWidth: 1.8, lineCap: .round, lineJoin: .round))
            }
        } else {
            Image(systemName: symbol(code, day: day).replacingOccurrences(of: ".fill", with: ""))
                .resizable()
                .scaledToFit()
                .symbolRenderingMode(.monochrome)
                .font(.system(size: 24, weight: .regular))
        }
    }
    private func description(_ code: Int) -> String {
        switch code {
        case 0: return "晴"
        case 1, 2: return "多云"
        case 3: return "阴"
        case 45, 48: return "雾"
        case 51...57: return "毛毛雨"
        case 71...77, 85, 86: return "雪"
        case 95...99: return "雷雨"
        default: return "雨"
        }
    }
    private var forecast: some View {
        let days = options["mode"].string == "daily"
        return GeometryReader { geo in
            let vertical = geo.size.height > geo.size.width * 0.9
            let room = vertical ? (geo.size.height - 30) / 30 : (geo.size.width - 16) / 50
            let rows = PanelRuntime.forecast(feed.value, daily: days, capacity: max(3, Int(room)))
            VStack(spacing: 4) {
                HStack {
                    PanelCaption(name: days ? (rows.count == 7 ? "7 天预报" : "预报") : "未来几小时", color: .panelMuted)
                    Spacer()
                    Text(settings["city"].string).foregroundColor(.panelDim)
                }.font(.system(size: 11)).frame(height: 14)
                if rows.isEmpty {
                    CardEmpty("暂无预报数据", "cloud")
                } else if vertical {
                    VStack(spacing: 0) {
                        ForEach(rows.indices, id: \.self) { i in
                            forecastCell(rows[i], i, days, true)
                        }
                    }
                } else {
                    HStack(spacing: 0) {
                        ForEach(rows.indices, id: \.self) { i in
                            forecastCell(rows[i], i, days, false)
                        }
                    }
                }
            }.lineLimit(1).minimumScaleFactor(0.6).monospacedDigit().padding(.horizontal, 12).padding(.vertical, 10)
        }
    }
    @ViewBuilder private func forecastCell(_ row: PanelRuntime.Forecast, _ i: Int, _ days: Bool, _ vertical: Bool)
        -> some View
    {
        let label = days ? dayName(row.time, i) : (i == 0 ? "现在" : String(row.time.dropFirst(11).prefix(2)))
        let title = Text(label).font(.system(size: 12)).foregroundColor(stage.inkSecondary)
        let temp =
            (Text(degrees(row.high)).font(.system(size: 14, weight: .medium)).foregroundColor(stage.inkPrimary)
                + Text(days && row.low.double != nil ? " " + degrees(row.low) : "").font(.system(size: 11.5))
                .foregroundColor(stage.inkTertiary))
        let rain = HStack(spacing: 3) {
            if let value = row.rain, value >= 20 {
                PanelDrop().fill(stage.focalAccent)
                    .frame(width: 11, height: 11)
                    .accessibilityHidden(true)
                Text(value.formatted() + "%")
                    .font(.system(size: 11.5, weight: .semibold, design: .monospaced))
            }
        }.foregroundColor(stage.focalAccent).frame(height: 16)
        if vertical {
            HStack(spacing: 4) {
                title
                Spacer(minLength: 0)
                if let code = row.code {
                    weatherIcon(code, day: row.day).frame(width: 16.8, height: 16.8).offset(y: -0.5)
                }
                temp.frame(width: days ? 48 : 28, alignment: .trailing)
                rain.frame(width: 46, alignment: .trailing)
            }.frame(maxHeight: .infinity)
        } else {
            VStack(spacing: 0) {
                Spacer(minLength: 0)
                title
                Spacer(minLength: 0)
                if let code = row.code {
                    weatherIcon(code, day: row.day).frame(width: 22.4, height: 22.4).offset(y: 0.5)
                }
                Spacer(minLength: 0)
                temp.offset(y: 0.5)
                Spacer(minLength: 0)
                rain.offset(y: 0.5)
                Spacer(minLength: 0)
            }.frame(maxWidth: .infinity)
        }
    }
    private func dayName(_ value: String, _ i: Int) -> String {
        if i == 0 { return "今天" }
        let f = DateFormatter()
        f.locale = Locale(identifier: "zh_CN")
        f.dateFormat = "yyyy-MM-dd"
        guard let date = f.date(from: String(value.prefix(10))) else { return String(value.suffix(5)) }
        f.dateFormat = "EEE"
        return f.string(from: date)
    }
}
