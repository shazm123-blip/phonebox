import Foundation

public enum PanelSchedule {
    public static func isNight(_ config: PanelValue, at date: Date, calendar: Calendar = .current) -> Bool {
        func minutes(_ raw: String) -> Int? {
            let parts = raw.split(separator: ":")
            guard parts.count == 2, let h = Int(parts[0]), let m = Int(parts[1]),
                (0...23).contains(h), (0...59).contains(m)
            else { return nil }
            return 60 * h + m
        }
        guard config["enabled"].bool(), let start = minutes(config["start"].string),
            let end = minutes(config["end"].string)
        else { return false }
        let t = calendar.component(.hour, from: date) * 60 + calendar.component(.minute, from: date)
        return start <= end ? t >= start && t < end : t >= start || t < end
    }

    /// Solar declination and equation of time evaluated twice for each event.
    /// The supplied location stays local to the phone.
    public static func prayers(
        at date: Date, options: PanelValue, weather: PanelValue,
        zone: TimeZone = .current
    ) -> [(String, Date)] {
        let place = options["lat"].string.isEmpty && options["lon"].string.isEmpty ? weather : options
        guard let lat = place["lat"].double, let lon = place["lon"].double,
            abs(lat) < 90, abs(lon) <= 180
        else { return [] }
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = zone
        let local = calendar.startOfDay(for: date)
        let utc = local.addingTimeInterval(Double(zone.secondsFromGMT(for: local)))
        let day = utc.timeIntervalSince1970 / 86400 - 10957.5 - lon / 360
        let rad = Double.pi / 180
        let method = options["method"].string
        let fajr: Double = ["isna": 15.0, "egypt": 19.5, "makkah": 18.5][method] ?? 18.0
        let isha: Double = ["isna": 15.0, "egypt": 17.5, "karachi": 18.0][method] ?? 17.0
        let factor = options["asr"].string == "hanafi" ? 2.0 : 1.0
        var hours = [5.0, 6, 12, 13, 18, 18]
        for _ in 0..<2 {
            for i in hours.indices {
                let d = day + hours[i] / 24
                let anomaly = (357.529 + 0.98560028 * d) * rad
                let q = (280.459 + 0.98564736 * d) * rad
                let lambda = q + (1.915 * sin(anomaly) + 0.020 * sin(2 * anomaly)) * rad
                let obliquity = (23.439 - 0.00000036 * d) * rad
                let ra = atan2(cos(obliquity) * sin(lambda), cos(lambda))
                let decl = asin(sin(obliquity) * sin(lambda))
                let noon = 12 - atan2(sin(q - ra), cos(q - ra)) / (15 * rad)
                let asr = -atan(1 / (factor + tan(abs(lat * rad - decl)))) / rad
                let angle: Double = [fajr, 0.833, 0, asr, 0.833, isha][i]
                let ratio = (-sin(angle * rad) - sin(decl) * sin(lat * rad)) / (cos(decl) * cos(lat * rad))
                if i == 2 {
                    hours[i] = noon
                } else if abs(ratio) <= 1 {
                    hours[i] = noon + (i < 2 ? -1 : 1) * acos(ratio) / (15 * rad)
                } else if i == 0 || i == 5 {
                    hours[i] = i == 0 ? 0 : 24
                } else {
                    return []
                }
            }
        }
        let night = 24 + hours[1] - hours[4]
        let midnight = options["highLat"].string == "midnight"
        hours[0] = max(hours[0], hours[1] - night * (midnight ? 0.5 : fajr / 60))
        hours[5] = min(hours[5], hours[4] + night * (midnight ? 0.5 : isha / 60))
        if method == "makkah" {
            var hijri = Calendar(identifier: .islamicUmmAlQura)
            hijri.timeZone = zone
            hours[5] = hours[4] + (hijri.component(.month, from: date) == 9 ? 2 : 1.5)
        }
        let names = ["Fajr", "Sunrise", "Dhuhr", "Asr", "Maghrib", "Isha"]
        let offsets = method == "diyanet" ? [0, -7, 5, 4, 7, 0] : [0, 0, 0, 0, 0, 0]
        return hours.indices.compactMap { i in
            if i == 1 && !options["sunrise"].bool() { return nil }
            let minutes = ((hours[i] - lon / 15) * 60).rounded() + Double(offsets[i])
            return (names[i], utc.addingTimeInterval(minutes * 60))
        }
    }
}
