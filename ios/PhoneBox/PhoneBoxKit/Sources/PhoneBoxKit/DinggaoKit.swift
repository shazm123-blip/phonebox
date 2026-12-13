import Foundation

/// Device-local appearance preference configurable from the iOS/iPadOS options sheet.
public enum DinggaoAppearanceOverride: String, CaseIterable, Equatable, Sendable {
    case system
    case light
    case dark
}

/// Resolved appearance & stage identity for Dinggao × Apple HIG themes,
/// respecting system appearance by default while remaining compatible with
/// explicit desktop-configured panel themes and device-local appearance overrides.
public struct DinggaoThemeResolution: Equatable, Sendable {
    public let isDark: Bool
    public let stageKey: String
    public let backgroundHex: String
    public let surfaceHex: String
    public let elevatedSurfaceHex: String
    public let insetSurfaceHex: String
    public let inkPrimaryHex: String
    public let inkSecondaryHex: String
    public let inkTertiaryHex: String
    public let focalAccentHex: String
    public let accentPillForegroundHex: String
    public let focalGlowHex: String
    public let warningHex: String
    public let dangerHex: String

    public static func resolve(
        themeName: String,
        systemIsDark: Bool,
        override: DinggaoAppearanceOverride = .system
    ) -> DinggaoThemeResolution {
        let normalized = themeName.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        switch override {
        case .light:
            if normalized == "white" {
                return .whiteLight
            }
            return .dinggaoLight
        case .dark:
            if normalized == "white" || normalized == "light" {
                return .dinggaoDark
            }
            return resolveWithoutOverride(normalized: normalized, systemIsDark: true)
        case .system:
            return resolveWithoutOverride(normalized: normalized, systemIsDark: systemIsDark)
        }
    }

    private static func resolveWithoutOverride(normalized: String, systemIsDark: Bool) -> DinggaoThemeResolution {
        switch normalized {
        case "", "default", "auto":
            return systemIsDark ? .dinggaoDark : .dinggaoLight
        case "white", "light":
            return .whiteLight
        case "amoled":
            return .legacyDark(stageKey: "amoled", bg: "000000", surface: "07090D", elevated: "0F131B", inset: "05070A")
        case "midnight":
            return .legacyDark(stageKey: "midnight", bg: "060A17", surface: "0C1224", elevated: "131C36", inset: "080D1B")
        case "warm":
            return .legacyDark(stageKey: "warm", bg: "0E0907", surface: "17110E", elevated: "211915", inset: "110C09")
        case "graphite":
            return .legacyDark(
                stageKey: "graphite", bg: "16181C", surface: "1E2229", elevated: "272C36", inset: "13161B",
                inkTertiary: "9BA9BC")
        case "terminal":
            return .legacyDark(stageKey: "terminal", bg: "020A05", surface: "08130C", elevated: "0E1E14", inset: "050E08")
        case "instrument":
            return .legacyDark(stageKey: "instrument", bg: "101215", surface: "171B21", elevated: "20252E", inset: "0C0E12")
        case "neumorphism":
            return .legacyDark(
                stageKey: "neumorphism", bg: "222A34", surface: "293340", elevated: "323E4E", inset: "1C232C",
                inkSecondary: "B4C2D3", inkTertiary: "A6B5C8", accentPillForeground: "7DD3FC")
        default:
            return systemIsDark ? .dinggaoDark : .dinggaoLight
        }
    }

    public static let whiteLight = DinggaoThemeResolution(
        isDark: false,
        stageKey: "white",
        backgroundHex: "FFFFFF",
        surfaceHex: "FFFFFF",
        elevatedSurfaceHex: "FFFFFF",
        insetSurfaceHex: "F1F3F7",
        inkPrimaryHex: "0F172A",
        inkSecondaryHex: "475569",
        inkTertiaryHex: "526071",
        focalAccentHex: "2563EB",
        accentPillForegroundHex: "1D4ED8",
        focalGlowHex: "38BDF8",
        warningHex: "92400E",
        dangerHex: "B91C1C"
    )

    public static let dinggaoDark = DinggaoThemeResolution(
        isDark: true,
        stageKey: "dinggao-dark",
        backgroundHex: "050608",
        surfaceHex: "0B0E14",
        elevatedSurfaceHex: "121722",
        insetSurfaceHex: "080A0F",
        inkPrimaryHex: "F8FAFC",
        inkSecondaryHex: "94A3B8",
        inkTertiaryHex: "8B9BB0",
        focalAccentHex: "38BDF8",
        accentPillForegroundHex: "38BDF8",
        focalGlowHex: "E0F2FE",
        warningHex: "FBBF24",
        dangerHex: "FCA5A5"
    )

    public static let dinggaoLight = DinggaoThemeResolution(
        isDark: false,
        stageKey: "dinggao-light",
        backgroundHex: "F8F9FB",
        surfaceHex: "FFFFFF",
        elevatedSurfaceHex: "FFFFFF",
        insetSurfaceHex: "F1F3F7",
        inkPrimaryHex: "0F172A",
        inkSecondaryHex: "475569",
        inkTertiaryHex: "526071",
        focalAccentHex: "2563EB",
        accentPillForegroundHex: "1D4ED8",
        focalGlowHex: "38BDF8",
        warningHex: "92400E",
        dangerHex: "B91C1C"
    )

    private static func legacyDark(
        stageKey: String, bg: String, surface: String, elevated: String, inset: String,
        inkSecondary: String = "94A3B8", inkTertiary: String = "8B9BB0", accentPillForeground: String = "38BDF8"
    ) -> DinggaoThemeResolution {
        DinggaoThemeResolution(
            isDark: true,
            stageKey: stageKey,
            backgroundHex: bg,
            surfaceHex: surface,
            elevatedSurfaceHex: elevated,
            insetSurfaceHex: inset,
            inkPrimaryHex: "F8FAFC",
            inkSecondaryHex: inkSecondary,
            inkTertiaryHex: inkTertiary,
            focalAccentHex: "38BDF8",
            accentPillForegroundHex: accentPillForeground,
            focalGlowHex: "E0F2FE",
            warningHex: "FBBF24",
            dangerHex: "FCA5A5"
        )
    }
}

/// Pure WCAG 2.1 contrast calculation used by visual-quality unit tests.
public enum DinggaoContrast {
    public static func relativeLuminance(hex: String) -> Double? {
        let cleaned = hex.trimmingCharacters(in: CharacterSet(charactersIn: "#"))
        guard cleaned.count == 6, let bits = Int(cleaned, radix: 16) else { return nil }
        func linear(_ channel: Int) -> Double {
            let s = Double(channel) / 255.0
            return s <= 0.03928 ? s / 12.92 : pow((s + 0.055) / 1.055, 2.4)
        }
        let r = linear((bits >> 16) & 0xFF)
        let g = linear((bits >> 8) & 0xFF)
        let b = linear(bits & 0xFF)
        return 0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    public static func ratio(foregroundHex: String, backgroundHex: String) -> Double? {
        guard let l1 = relativeLuminance(hex: foregroundHex),
            let l2 = relativeLuminance(hex: backgroundHex)
        else { return nil }
        let hi = max(l1, l2)
        let lo = min(l1, l2)
        return (hi + 0.05) / (lo + 0.05)
    }

    /// Alpha-composites a semi-transparent foreground hex over an opaque background hex
    /// so WCAG contrast tests can verify tinted pill surfaces accurately.
    public static func compositeHex(foregroundHex: String, alpha: Double, over backgroundHex: String) -> String? {
        let fgClean = foregroundHex.trimmingCharacters(in: CharacterSet(charactersIn: "#"))
        let bgClean = backgroundHex.trimmingCharacters(in: CharacterSet(charactersIn: "#"))
        guard fgClean.count == 6, bgClean.count == 6,
            let fg = Int(fgClean, radix: 16), let bg = Int(bgClean, radix: 16)
        else { return nil }
        let a = min(1.0, max(0.0, alpha))
        func mix(_ f: Int, _ b: Int) -> Int {
            min(255, max(0, Int((Double(f) * a + Double(b) * (1.0 - a)).rounded())))
        }
        let r = mix((fg >> 16) & 0xFF, (bg >> 16) & 0xFF)
        let g = mix((fg >> 8) & 0xFF, (bg >> 8) & 0xFF)
        let b = mix(fg & 0xFF, bg & 0xFF)
        return String(format: "%02X%02X%02X", r, g, b)
    }
}

/// Real sunrise-to-sunset daylight progress for the compact Dinggao #323 Solar Arc.
public struct PanelSolarArc: Equatable, Sendable {
    /// Progress across daylight in `[0, 1]`. Before sunrise = `0`, after sunset = `1`.
    public let progress: Double
    /// Normalized solar elevation `sin(progress * pi)` in `[0, 1]` during daylight, `0` at night.
    public let altitude: Double
    public let isDaylight: Bool
    public let sunriseLabel: String
    public let sunsetLabel: String

    public static func compute(
        sunriseISO: String,
        sunsetISO: String,
        now: Date,
        calendar: Calendar = .current
    ) -> PanelSolarArc? {
        guard let riseMinutes = parseClockMinutes(sunriseISO),
            let setMinutes = parseClockMinutes(sunsetISO),
            setMinutes > riseMinutes
        else { return nil }
        let comps = calendar.dateComponents([.hour, .minute, .second], from: now)
        let nowMinutes = Double(comps.hour ?? 0) * 60.0 + Double(comps.minute ?? 0) + Double(comps.second ?? 0) / 60.0
        let span = Double(setMinutes - riseMinutes)
        let raw = (nowMinutes - Double(riseMinutes)) / span
        let clamped = min(1.0, max(0.0, raw))
        let daylight = nowMinutes >= Double(riseMinutes) && nowMinutes <= Double(setMinutes)
        let alt = daylight ? sin(clamped * .pi) : 0.0
        return PanelSolarArc(
            progress: clamped,
            altitude: alt,
            isDaylight: daylight,
            sunriseLabel: formatMinutes(riseMinutes),
            sunsetLabel: formatMinutes(setMinutes)
        )
    }

    /// Parses Open-Meteo `YYYY-MM-DDTHH:MM` or `HH:MM` timestamps into minutes since midnight.
    private static func parseClockMinutes(_ raw: String) -> Int? {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard trimmed.count >= 5 else { return nil }
        let timePart: Substring
        if let idx = trimmed.firstIndex(of: "T") {
            timePart = trimmed[trimmed.index(after: idx)...].prefix(5)
        } else {
            timePart = trimmed.suffix(5)
        }
        let parts = timePart.split(separator: ":")
        guard parts.count == 2,
            let h = Int(parts[0]), let m = Int(parts[1]),
            (0...23).contains(h), (0...59).contains(m)
        else { return nil }
        return h * 60 + m
    }

    private static func formatMinutes(_ total: Int) -> String {
        String(format: "%02d:%02d", total / 60, total % 60)
    }
}
