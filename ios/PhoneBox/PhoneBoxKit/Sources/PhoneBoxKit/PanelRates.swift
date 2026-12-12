import Foundation

#if canImport(FoundationXML)
    import FoundationXML
#endif

/// Observations in local currency units per USD. Cross rates use only observations known by that day.
public enum PanelRates {
    public typealias Series = [String: Double]
    public static func pair(_ base: String, _ quote: String, _ history: [String: Series]) -> [(String, Double)] {
        let a = history[base] ?? [:]
        let b = history[quote] ?? [:]
        var av: Double? = base == "USD" ? 1 : nil
        var bv: Double? = quote == "USD" ? 1 : nil
        var result = [(String, Double)]()
        for date in Set(a.keys).union(b.keys).sorted() {
            if let x = a[date], x > 0, x.isFinite { av = x }
            if let y = b[date], y > 0, y.isFinite { bv = y }
            if let av, let bv, (bv / av).isFinite { result.append((date, bv / av)) }
        }
        return result
    }
    /// Only compare dates observed by both banks. A carried quote is useful for display but would distort change.
    public static func comparable(_ base: String, _ quote: String, _ history: [String: Series]) -> [Double] {
        pair(base, quote, history).compactMap { date, rate in
            let left = base == "USD" || (history[base]?[date] ?? 0) > 0
            let right = quote == "USD" || (history[quote]?[date] ?? 0) > 0
            return left && right ? rate : nil
        }
    }

    static func amount(_ raw: String) -> Double? {
        guard let value = Double(raw.filter { !$0.isWhitespace }.replacingOccurrences(of: ",", with: ".")), value > 0,
            value.isFinite
        else { return nil }
        return value
    }
    public static func argentina(_ json: PanelValue) -> Series {
        var result = Series()
        for day in json["results"].list {
            let details = day["detalle"].list.first { $0["codigoMoneda"].string == "USD" }
            if let rate = amount(details?["tipoCotizacion"].string ?? ""), day["fecha"].string.count == 10 {
                result[day["fecha"].string] = rate
            }
        }
        return result
    }
    public static func colombia(_ text: String) -> Series {
        func cells(_ line: Substring) -> [String] {
            var values = [String]()
            var current = ""
            var quoted = false
            for ch in line {
                if ch == "\"" {
                    quoted.toggle()
                } else if ch == "," && !quoted {
                    values.append(current)
                    current = ""
                } else {
                    current.append(ch)
                }
            }
            values.append(current)
            return values.map { $0.trimmingCharacters(in: .whitespaces) }
        }
        let lines = text.replacingOccurrences(of: "\u{FEFF}", with: "").split(whereSeparator: { $0.isNewline })
        guard let first = lines.first else { return [:] }
        let keys = cells(first).map { $0.lowercased() }
        guard let i = keys.firstIndex(where: { ["fecha", "time_period", "time period", "periodo"].contains($0) }),
            let j = keys.firstIndex(where: { ["valor", "obs_value", "obs value", "observation_value"].contains($0) })
        else { return [:] }
        var result = Series()
        for row in lines.dropFirst() {
            let fields = cells(row)
            if fields.count > max(i, j), fields[i].count == 10, let amount = amount(fields[j]) {
                result[fields[i]] = amount
            }
        }
        return result
    }

    public static func russianUSD(_ data: Data) -> String? { XMLRates.load(data)?.usd }
    public static func russia(_ data: Data) -> Series { XMLRates.load(data)?.series ?? [:] }
    private final class XMLRates: NSObject, XMLParserDelegate {
        var series = Series()
        var usd: String?
        var id = "", date = "", text = ""
        var nominal: Double?
        static func load(_ data: Data) -> XMLRates? {
            let parser = XMLParser(data: data)
            let delegate = XMLRates()
            parser.delegate = delegate
            parser.shouldResolveExternalEntities = false
            return parser.parse() ? delegate : nil
        }
        func parser(
            _ parser: XMLParser, didStartElement name: String, namespaceURI: String?, qualifiedName: String?,
            attributes: [String: String]
        ) {
            text = ""
            if name == "Item" { id = attributes["ID"] ?? "" }
            if name == "Record" {
                date = (attributes["Date"] ?? "").components(separatedBy: ".").reversed().joined(separator: "-")
                nominal = nil
            }
        }
        func parser(_ parser: XMLParser, foundCharacters string: String) { text += string }
        func parser(_ parser: XMLParser, didEndElement name: String, namespaceURI: String?, qualifiedName: String?) {
            if name == "ISO_Char_Code", text.trimmingCharacters(in: .whitespacesAndNewlines) == "USD" { usd = id }
            if name == "Nominal" { nominal = PanelRates.amount(text) }
            if name == "Value", date.count == 10, let nominal, let value = PanelRates.amount(text) {
                series[date] = value / nominal
            }
        }
    }
}
