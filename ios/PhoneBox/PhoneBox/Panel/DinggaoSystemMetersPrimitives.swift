import PhoneBoxKit
import SwiftUI

// MARK: - Dinggao Monthly Budget Cap 21-Tick System Resource Meters (Page 4 Bottom-Left `meters`)

/// System resource meters card (`RAM`, `VRAM`, `Swap`, and dual-column `Disk` mini-cards)
/// aligned with Page 4's `#304` telemetry charts and Page 2's 21-tick precision optical meters.
/// - Strict Dinggao sole-accent Ice-Blue/Cobalt bars (60fps damped, 0% idle CPU)
/// - Semantic calibrated Amber (`>= 85%`) & Crimson (`>= 95%`) paired with explicit SF Symbols
/// - WCAG AA/AAA text contrast in both Light and Dark appearances (replaces legacy `#d5dce5`)
struct DinggaoSystemMetersCard: View {
    let pc: Value
    @Environment(\.panelReadingWidth) private var readingWidth
    @Environment(\.dinggaoStage) private var stage
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var uptimeLabel: String? {
        let sec = pc["uptimeSec"].int()
        guard sec > 0 else { return nil }
        let hours = sec / 3600
        let mins = (sec / 60) % 60
        if hours >= 24 {
            let days = hours / 24
            let remH = hours % 24
            return remH > 0 ? "已运行 \(days) 天 \(remH) 时" : "已运行 \(days) 天"
        }
        return hours > 0 ? "已运行 \(hours) 时 \(mins) 分" : "已运行 \(mins) 分"
    }

    var body: some View {
        let gpu = pc["gpu"]
        let hasVRAM = (gpu["vramTotal"].double ?? 0) > 0
        let hasSwap = (pc["swapTotalGb"].double ?? 0) > 0
        let disks = pc["disks"].list

        VStack(alignment: .leading, spacing: 0) {
            // Architectural Header Row (Matches Page 4's 3 #304 Telemetry Charts 1:1)
            PanelRow(spacing: 8) {
                HStack(spacing: 6) {
                    Image(systemName: "square.stack.3d.up")
                        .panelFont(size: 11.5, weight: .semibold)
                        .foregroundColor(stage.focalAccent)
                        .accessibilityHidden(true)
                    Text("系统资源")
                        .panelFont(size: 12, weight: .semibold)
                        .foregroundColor(stage.inkSecondary)
                }

                .accessibilityElement(children: .ignore)
                .accessibilityLabel("系统资源")

                if readingWidth == nil { Spacer(minLength: 8) }

                if let uptimeLabel {
                    Text(uptimeLabel)
                        .panelFont(size: 11, weight: .medium, design: .monospaced)
                        .monospacedDigit()
                        .foregroundColor(stage.inkTertiary)
                        .lineLimit(readingWidth == nil ? 1 : nil)
                }
            }
            .padding(.bottom, 12)

            PanelList {
                VStack(alignment: .leading, spacing: 11) {
                    DinggaoResourceMeterRow(
                        symbol: "memorychip",
                        title: "内存",
                        used: pc["ramUsedGb"].double,
                        total: pc["ramTotalGb"].double,
                        unit: "GB"
                    )

                    if hasVRAM {
                        let gpuName = gpu["name"].string
                        DinggaoResourceMeterRow(
                            symbol: "cube.transparent",
                            title: gpuName.isEmpty ? "VRAM" : "VRAM · \(gpuName)",
                            used: gpu["vramUsed"].double,
                            total: gpu["vramTotal"].double,
                            unit: "GB"
                        )
                    }

                    if hasSwap {
                        DinggaoResourceMeterRow(
                            symbol: "arrow.left.arrow.right",
                            title: "Swap 交换分区",
                            used: pc["swapUsedGb"].double,
                            total: pc["swapTotalGb"].double,
                            unit: "GB"
                        )
                    }

                    // Bottom Symmetric Disk Storage Mini-Cards (2-column grid when >= 3 drives)
                    if !disks.isEmpty {
                        if disks.count <= 2 && readingWidth == nil {
                            HStack(spacing: 9) {
                                ForEach(disks.indices, id: \.self) { i in
                                    let disk = disks[i]
                                    let rawName = disk["name"].string
                                    let displayName = (rawName.isEmpty || rawName == "/") ? "系统磁盘" : rawName
                                    DinggaoDiskStorageTile(
                                        name: displayName,
                                        usedGb: disk["usedGb"].double,
                                        totalGb: disk["totalGb"].double
                                    )
                                }
                            }
                            .padding(.top, 2)
                        } else {
                            let cols = Array(repeating: GridItem(.flexible(), spacing: 9), count: readingWidth == nil ? 2 : 1)
                            LazyVGrid(columns: cols, spacing: 9) {
                                ForEach(disks.indices, id: \.self) { i in
                                    let disk = disks[i]
                                    let rawName = disk["name"].string
                                    let displayName = (rawName.isEmpty || rawName == "/") ? "系统磁盘" : rawName
                                    DinggaoDiskStorageTile(
                                        name: displayName,
                                        usedGb: disk["usedGb"].double,
                                        totalGb: disk["totalGb"].double
                                    )
                                }
                            }
                            .padding(.top, 2)
                        }
                    }
                }
            }
        }
        .padding(16)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }
}

/// Reusable 21-tick precision optical resource meter row (`RAM` / `VRAM` / `Swap` / `GPU`).
struct DinggaoResourceMeterRow: View {
    let symbol: String
    let title: String
    let used: Double?
    let total: Double?
    let unit: String

    @Environment(\.panelReadingWidth) private var readingWidth
    @Environment(\.dinggaoStage) private var stage
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var ratio: Double {
        guard let u = used, let t = total, t > 0 else { return 0 }
        return min(1.0, max(0.0, u / t))
    }

    private var severity: DinggaoQuotaSeverity {
        let pct = ratio * 100.0
        if pct >= 95.0 { return .critical }
        if pct >= 85.0 { return .warning }
        return .normal
    }

    private var detailString: String {
        guard let u = used, let t = total, t > 0 else { return "—" }
        if unit == "%" {
            return String(format: "%.0f%%", min(100, max(0, u)))
        }
        return "\(Self.compact(u)) / \(Self.compact(t)) \(unit)"
    }

    var body: some View {
        let hasData = used != nil && (total ?? 0) > 0
        let pctInt = Int((ratio * 100.0).rounded())
        let tint = severity.tintColor(in: stage)
        let isAlert = hasData && severity != .normal

        VStack(alignment: .leading, spacing: 6) {
            PanelRow(spacing: 6) {
                HStack(spacing: 6) {
                    Image(systemName: isAlert ? (severity.symbolName ?? symbol) : symbol)
                        .panelFont(size: 11, weight: .semibold)
                        .foregroundColor(isAlert ? tint : stage.inkSecondary)
                        .frame(width: readingWidth == nil ? 14 : nil)

                    Text(title)
                        .panelFont(size: 12.5, weight: .semibold)
                        .foregroundColor(stage.inkPrimary)
                        .lineLimit(readingWidth == nil ? 1 : nil)
                        .truncationMode(.tail)
                }

                if readingWidth == nil { Spacer(minLength: 6) }

                Text(detailString)
                    .panelFont(size: 11.5, weight: .medium, design: .monospaced)
                    .monospacedDigit()
                    .foregroundColor(isAlert && unit == "%" ? tint : stage.inkSecondary)
                    .lineLimit(readingWidth == nil ? 1 : nil)
                    .fixedSize(horizontal: readingWidth == nil, vertical: false)

                if unit != "%", hasData {
                    if isAlert {
                        HStack(spacing: 4) {
                            if let sym = severity.symbolName {
                                Image(systemName: sym)
                                    .panelFont(size: 11, weight: .semibold)
                            }
                            Text("\(pctInt)%")
                                .panelFont(size: 11.5, weight: .semibold, design: .monospaced)
                                .monospacedDigit()
                        }
                        .foregroundColor(tint)
                        .fixedSize(horizontal: readingWidth == nil, vertical: false)
                    } else {
                        Text("\(pctInt)%")
                            .panelFont(size: 11.5, weight: .semibold, design: .monospaced)
                            .monospacedDigit()
                            .foregroundColor(stage.inkPrimary)
                            .fixedSize(horizontal: readingWidth == nil, vertical: false)
                    }
                }
            }

            DinggaoPrecisionCapBar(
                targetFraction: ratio,
                elapsedFraction: nil,
                severity: severity,
                stage: stage,
                reduceMotion: reduceMotion
            )
            .frame(height: 13)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(title)
        .accessibilityValue(
            !hasData
                ? "暂无数据"
                : (unit == "%" ? detailString : "\(detailString)，\(pctInt)%")
        )
    }

    private static func compact(_ v: Double) -> String {
        String(format: "%.1f", v).replacingOccurrences(of: ".0", with: "", options: .anchored.union(.backwards))
    }
}

/// Recessed storage volume mini-card for bottom row of `DinggaoSystemMetersCard`.
private struct DinggaoDiskStorageTile: View {
    let name: String
    let usedGb: Double?
    let totalGb: Double?

    @Environment(\.panelReadingWidth) private var readingWidth
    @Environment(\.dinggaoStage) private var stage

    private var ratio: Double {
        guard let u = usedGb, let t = totalGb, t > 0 else { return 0 }
        return min(1.0, max(0.0, u / t))
    }

    private var severity: DinggaoQuotaSeverity {
        let pct = ratio * 100.0
        if pct >= 95.0 { return .critical }
        if pct >= 85.0 { return .warning }
        return .normal
    }

    var body: some View {
        let hasData = usedGb != nil && (totalGb ?? 0) > 0
        let pct = Int((ratio * 100.0).rounded())
        let tint = severity.tintColor(in: stage)
        let isAlert = hasData && severity != .normal
        let shape = RoundedRectangle(cornerRadius: 8, style: .continuous)

        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 5) {
                Image(systemName: isAlert ? (severity.symbolName ?? "internaldrive") : "internaldrive")
                    .panelFont(size: 11, weight: .semibold)
                    .foregroundColor(isAlert ? tint : stage.inkSecondary)

                Text(name)
                    .panelFont(size: 12, weight: .semibold)
                    .foregroundColor(stage.inkPrimary)
                    .lineLimit(readingWidth == nil ? 1 : nil)
                    .minimumScaleFactor(0.8)

                Spacer(minLength: 4)

                Text(hasData ? "\(pct)%" : "—")
                    .panelFont(size: 12, weight: .semibold, design: .monospaced)
                    .monospacedDigit()
                    .foregroundColor(hasData ? (isAlert ? tint : stage.inkSecondary) : stage.inkTertiary)
            }

            GeometryReader { geo in
                let w = max(1, geo.size.width)
                let fillW: CGFloat = ratio > 0.001 ? min(w, max(4, w * CGFloat(ratio))) : 0
                ZStack(alignment: .leading) {
                    Capsule(style: .continuous)
                        .fill(stage.surface)
                        .overlay(Capsule(style: .continuous).strokeBorder(stage.hairline, lineWidth: 0.65))
                    if fillW > 0 {
                        Capsule(style: .continuous)
                            .fill(
                                LinearGradient(
                                    colors: isAlert ? [tint.opacity(0.85), tint] : [stage.focalDeep, stage.focalAccent],
                                    startPoint: .leading,
                                    endPoint: .trailing
                                )
                            )
                            .frame(width: fillW)
                    }
                }
            }
            .frame(height: 6)

            if let u = usedGb, let t = totalGb, t > 0 {
                Text("\(Self.formatCapacity(u)) / \(Self.formatCapacity(t))")
                    .panelFont(size: 11, weight: .medium, design: .monospaced)
                    .monospacedDigit()
                    .foregroundColor(stage.inkSecondary)
                    .lineLimit(readingWidth == nil ? 1 : nil)
                    .minimumScaleFactor(0.78)
            }
        }
        .padding(.horizontal, 11)
        .padding(.vertical, 9)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(shape.fill(stage.insetSurface))
        .overlay(
            shape.strokeBorder(
                isAlert ? tint.opacity(0.35) : stage.hairline,
                lineWidth: 0.75
            )
        )
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("磁盘 \(name)")
        .accessibilityValue(
            hasData
                ? "已用 \(pct)%，\(Self.formatCapacity(usedGb!)) / \(Self.formatCapacity(totalGb!))"
                : "暂无数据"
        )
    }

    private static func formatCapacity(_ gb: Double) -> String {
        if gb >= 1000 {
            return String(format: "%.1f TB", gb / 1000.0)
                .replacingOccurrences(of: ".0 TB", with: " TB")
        }
        return String(format: "%.0f GB", gb.rounded())
    }
}
