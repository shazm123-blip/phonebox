import Foundation

#if canImport(FoundationNetworking)
    import FoundationNetworking
#endif

public struct PanelPublicFeed: Sendable {
    private typealias Value = PanelValue
    let type: String
    let options, weather: PanelValue
    var base: String { options["base"].string.isEmpty ? "EUR" : options["base"].string.uppercased() }
    var currency: String { options["currency"].string.isEmpty ? "usd" : options["currency"].string.lowercased() }

    public init(type: String, options: PanelValue, weather: PanelValue) {
        self.type = type
        self.options = options
        self.weather = weather
    }
    public static func forecastURL(_ settings: PanelValue) -> URL? {
        guard let lat = settings["lat"].double, let lon = settings["lon"].double,
            abs(lat) <= 90, abs(lon) <= 180
        else { return nil }
        var path =
            "https://api.open-meteo.com/v1/forecast?latitude=\(lat)&longitude=\(lon)&current=temperature_2m,apparent_temperature,weather_code,is_day,relative_humidity_2m&hourly=temperature_2m,weather_code,precipitation_probability,is_day&daily=precipitation_probability_max,weather_code,temperature_2m_max,temperature_2m_min,sunrise,sunset&timezone=auto"
        if !settings["model"].string.isEmpty { path += "&models=" + PanelService.escape(settings["model"].string) }
        return URL(string: path)
    }
    private static func bytes(_ path: String) async -> Data {
        guard !Task.isCancelled, let url = URL(string: path),
            let (data, r) = try? await URLSession.shared.data(for: URLRequest(url: url, timeoutInterval: 12)),
            (r as? HTTPURLResponse)?.statusCode == 200
        else { return Data() }
        return data
    }
    private static func json(_ path: String) async -> Value { Value.parse(await bytes(path)) }
    public func load() async -> [PanelValue] {
        switch type {
        case "air":
            guard let lat = weather["lat"].double, let lon = weather["lon"].double, abs(lat) <= 90, abs(lon) <= 180
            else { return [] }
            let d = await Self.json(
                "https://air-quality-api.open-meteo.com/v1/air-quality?latitude=\(lat)&longitude=\(lon)&current=european_aqi,pm2_5,pm10,ozone,nitrogen_dioxide&timezone=auto"
            )
            return d["current"]["european_aqi"].double == nil ? [] : [d["current"]]
        case "crypto":
            let requested = options["coins"].names.prefix(8).joined(separator: ",").lowercased()
            let coins = requested.isEmpty ? "bitcoin,ethereum,solana" : requested
            let d = await Self.json(
                "https://api.coingecko.com/api/v3/coins/markets?vs_currency=" + PanelService.escape(currency) + "&ids="
                    + PanelService.escape(coins) + "&sparkline=true&price_change_percentage=24h")
            return d.list
        case "exchange": return await rates()
        default:
            let ids = await Self.json("https://hacker-news.firebaseio.com/v0/topstories.json")
            return await withTaskGroup(of: (Int, Value).self) { group in
                for (rank, id) in ids.list.prefix(15).enumerated() {
                    group.addTask {
                        (rank, await Self.json("https://hacker-news.firebaseio.com/v0/item/\(id.int()).json"))
                    }
                }
                var result = [(Int, Value)]()
                for await row in group where !row.1["title"].string.isEmpty { result.append(row) }
                return result.sorted { $0.0 < $1.0 }.map { $0.1 }
            }
        }
    }
    private func rates() async -> [Value] {
        let input = options["symbols"].names
        var seen = Set<String>()
        let targets = (input.isEmpty ? ["TRY", "USD", "GBP"] : input).map { $0.uppercased() }.filter {
            $0 != base && $0.count == 3 && seen.insert($0).inserted
        }.prefix(8)
        let included = [base] + Array(targets)
        let special = ["RUB": "CBR", "ARS": "BCRA", "COP": "BanRep", "USD": "USD"]
        let ordinary = included.filter { special[$0] == nil }
        let date = DateFormatter()
        date.locale = Locale(identifier: "en_US_POSIX")
        date.dateFormat = "yyyy-MM-dd"
        let start = Date().addingTimeInterval(-31 * 86400)
        let from = date.string(from: start)
        let to = date.string(from: Date())
        var history = [String: PanelRates.Series]()
        if !ordinary.isEmpty {
            let data = await Self.json(
                "https://api.frankfurter.dev/v1/\(from)..?base=USD&symbols="
                    + PanelService.escape(ordinary.joined(separator: ",")))
            if case .object(let rows) = data["rates"] {
                for (day, observation) in rows {
                    for code in ordinary {
                        if let v = observation[code].double, v > 0 { history[code, default: [:]][day] = v }
                    }
                }
            }
        }
        if included.contains("COP") && options["banrep"].bool() {
            let data = await Self.bytes(
                "https://totoro.banrep.gov.co/sdmx/rest/data/BANREP.CIE,DF_TRM,1.0/?startPeriod=\(from)&endPeriod=\(to)&dimensionAtObservation=TIME_PERIOD&detail=full&format=csv"
            )
            history["COP"] = PanelRates.colombia(String(decoding: data, as: UTF8.self))
        }
        if included.contains("ARS") && options["bcra"].bool() {
            date.timeZone = TimeZone(identifier: "America/Argentina/Buenos_Aires")
            let data = await Self.json(
                "https://api.bcra.gob.ar/estadisticascambiarias/v1.0/Cotizaciones/USD?fechaDesde=\(date.string(from:start))&fechaHasta=\(date.string(from:Date()))"
            )
            history["ARS"] = PanelRates.argentina(data)
        }
        if included.contains("RUB") && options["cbr"].bool() {
            let dir = await Self.bytes("https://www.cbr.ru/scripts/XML_valFull.asp")
            if let usd = PanelRates.russianUSD(dir) {
                date.timeZone = TimeZone(identifier: "Europe/Moscow")
                date.dateFormat = "dd/MM/yyyy"
                let data = await Self.bytes(
                    "https://www.cbr.ru/scripts/XML_dynamic.asp?date_req1=\(PanelService.escape(date.string(from:start)))&date_req2=\(PanelService.escape(date.string(from:Date())))&VAL_NM_RQ="
                        + PanelService.escape(usd))
                history["RUB"] = PanelRates.russia(data)
            }
        }
        guard history.values.contains(where: { !$0.isEmpty }) else { return [] }
        return targets.map { code in
            let pairs = PanelRates.pair(base, code, history)
            let source = [base, code].filter { $0 != "USD" }.map { special[$0] ?? "ECB" }
            let label = source.first == source.last ? source.first ?? "" : source.joined(separator: "/")
            return .object([
                "symbol": .text(code), "source": .text(label), "date": .text(pairs.last?.0 ?? "无报价"),
                "price": pairs.last.map { Value.number($0.1) } ?? .null,
                "history": .array(PanelRates.comparable(base, code, history).map(Value.number)),
            ])
        }
    }
}
