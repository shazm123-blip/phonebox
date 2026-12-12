import PhoneBoxKit
import SwiftUI

// MARK: - Dinggao Page 5 Process Monitor Primitives (Export Format Selector + Storage Breakdown Bar)

/// Tactile 60fps spring-sliding sort selector (`CPU` / `内存`) with `>= 44 pt` Apple HIG touch targets.
struct DinggaoProcessSortSegment: View {
    @Binding var byMemory: Bool
    @Environment(\.dinggaoStage) private var stage
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Namespace private var pillNamespace

    var body: some View {
        HStack(spacing: 2) {
            segmentButton(title: "CPU", symbol: "cpu", isMemory: false)
            segmentButton(title: "内存", symbol: "memorychip", isMemory: true)
        }
        .padding(.horizontal, 4)
        .frame(height: 44)
        .background {
            Capsule(style: .continuous)
                .fill(stage.insetSurface)
                .overlay(Capsule(style: .continuous).strokeBorder(stage.hairline, lineWidth: 0.8))
                .frame(height: 32)
                .allowsHitTesting(false)
        }
        .buttonStyle(.plain)
    }

    private func segmentButton(title: String, symbol: String, isMemory: Bool) -> some View {
        let selected = byMemory == isMemory
        return Button {
            guard byMemory != isMemory else { return }
            if reduceMotion {
                byMemory = isMemory
            } else {
                withAnimation(.spring(response: 0.30, dampingFraction: 0.78)) {
                    byMemory = isMemory
                }
            }
        } label: {
            HStack(spacing: 4.5) {
                Image(systemName: symbol)
                    .font(.system(size: 10.5, weight: .semibold))
                    .foregroundColor(selected ? stage.focalAccent : stage.inkTertiary)
                Text(title)
                    .font(.system(size: 11.5, weight: selected ? .semibold : .medium))
                    .foregroundColor(selected ? stage.inkPrimary : stage.inkSecondary)
            }
            .padding(.horizontal, 12)
            .frame(minWidth: 64)
            .frame(height: 26)
            .background {
                if selected {
                    Capsule(style: .continuous)
                        .fill(stage.isDark ? stage.elevatedSurface : stage.surface)
                        .overlay(
                            Capsule(style: .continuous)
                                .strokeBorder(stage.focalAccent.opacity(stage.isDark ? 0.38 : 0.28), lineWidth: 0.8)
                        )
                        .shadow(
                            color: stage.noShadows
                                ? .clear
                                : (stage.isDark ? .black.opacity(0.35) : Color(panelHex: "0F172A").opacity(0.08)),
                            radius: 5, x: 0, y: 1.5
                        )
                        .matchedGeometryEffect(id: "procSortPill", in: pillNamespace)
                }
            }
            .frame(minHeight: 44)
            .contentShape(Rectangle())
        }
        .accessibilityLabel("按\(title)排序")
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

/// Monochrome-graded Top-4 `Storage Breakdown Bar` summarizing CPU or RAM distribution across processes.
struct DinggaoProcessBreakdownBar: View {
    let segments: [DinggaoProcessBreakdown.Segment]
    let byMemory: Bool

    @Environment(\.dinggaoStage) private var stage

    private func segmentColor(at index: Int, isOther: Bool) -> Color {
        if isOther {
            return stage.isDark ? Color.white.opacity(0.14) : Color(panelHex: "0F172A").opacity(0.12)
        }
        switch index {
        case 0: return stage.focalAccent
        case 1: return stage.isDark ? Color(panelHex: "2563EB") : Color(panelHex: "1D4ED8").opacity(0.75)
        case 2: return stage.focalAccent.opacity(stage.isDark ? 0.48 : 0.45)
        default: return stage.inkSecondary.opacity(stage.isDark ? 0.46 : 0.38)
        }
    }

    var body: some View {
        if !segments.isEmpty {
            VStack(alignment: .leading, spacing: 7) {
                GeometryReader { geo in
                    let gap: CGFloat = 2.0
                    let totalGap = gap * CGFloat(max(0, segments.count - 1))
                    let usable = max(1, geo.size.width - totalGap)
                    let rawWidths = segments.map { max(4, usable * CGFloat(max(0, $0.fraction))) }
                    let rawSum = max(1, rawWidths.reduce(0, +))
                    let scale = rawSum > usable ? (usable / rawSum) : 1.0
                    HStack(spacing: gap) {
                        ForEach(segments.indices, id: \.self) { i in
                            let seg = segments[i]
                            RoundedRectangle(cornerRadius: 3.5, style: .continuous)
                                .fill(segmentColor(at: i, isOther: seg.isOther))
                                .frame(width: rawWidths[i] * scale)
                        }
                    }
                }
                .frame(height: 7)

                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 14) {
                        ForEach(segments.indices, id: \.self) { i in
                            let seg = segments[i]
                            HStack(spacing: 5) {
                                Circle()
                                    .fill(segmentColor(at: i, isOther: seg.isOther))
                                    .frame(width: 6, height: 6)
                                Text(seg.name)
                                    .font(.system(size: 11, weight: .medium))
                                    .foregroundColor(seg.isOther ? stage.inkTertiary : stage.inkSecondary)
                                    .lineLimit(1)
                                    .fixedSize(horizontal: true, vertical: false)
                                Text(
                                    byMemory
                                        ? DinggaoProcessFormat.memory(mb: seg.value)
                                        : DinggaoProcessFormat.cpu(seg.value)
                                )
                                .font(.system(size: 11, weight: .semibold, design: .monospaced))
                                .monospacedDigit()
                                .foregroundColor(seg.isOther ? stage.inkTertiary : stage.inkPrimary)
                                .lineLimit(1)
                                .fixedSize(horizontal: true, vertical: false)
                            }
                        }
                    }
                }
                .reservesPanelDrag()
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 9)
            .background(
                RoundedRectangle(cornerRadius: 12, style: .continuous)
                    .fill(stage.insetSurface)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 12, style: .continuous)
                    .strokeBorder(stage.hairline, lineWidth: 0.75)
            )
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(byMemory ? "内存占用分布" : "CPU 占用分布")
            .accessibilityValue(
                segments.map { seg in
                    let val = byMemory ? DinggaoProcessFormat.memory(mb: seg.value) : DinggaoProcessFormat.cpu(seg.value)
                    return "\(seg.name) \(val)"
                }.joined(separator: "，")
            )
        }
    }
}

/// Precision process group card row (`>= 54 pt` compliant touch height, rank index, count pill,
/// lock badge, dual aligned CPU/RAM metrics, and bottom relative-load hairline).
struct DinggaoProcessRowCard: View {
    let rank: Int
    let row: Value
    let byMemory: Bool
    let peakMetric: Double

    @Environment(\.dinggaoStage) private var stage

    private var title: String { row.first("title", "name").or("未命名进程") }
    private var count: Int { row["count"].int() }
    private var cpu: Double { row["cpu"].double ?? 0 }
    private var memMb: Double { row["memMb"].double ?? 0 }
    private var locked: Bool { row["locked"].bool() }
    private var highCPU: Bool { DinggaoProcessFormat.isHighCPU(cpu) }

    private var barRatio: Double {
        let activeVal = byMemory ? memMb : cpu
        let denom = max(1.0, peakMetric)
        return min(1.0, max(0.0, activeVal / denom))
    }

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 13, style: .continuous)
        let accent = highCPU ? stage.danger : stage.focalAccent

        VStack(spacing: 0) {
            HStack(spacing: 9) {
                // Rank index
                Text(String(format: "%02d", rank))
                    .font(.system(size: 11, weight: .semibold, design: .monospaced))
                    .monospacedDigit()
                    .foregroundColor(rank <= 3 ? accent : stage.inkTertiary)
                    .frame(width: 20, alignment: .leading)

                // Process title + optional instance count & lock badge
                HStack(spacing: 6) {
                    Text(title)
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundColor(stage.inkPrimary)
                        .lineLimit(1)
                        .truncationMode(.tail)

                    if count > 1 {
                        Text("×\(count)")
                            .font(.system(size: 10.5, weight: .semibold, design: .monospaced))
                            .monospacedDigit()
                            .foregroundColor(stage.inkSecondary)
                            .padding(.horizontal, 5.5)
                            .padding(.vertical, 1.5)
                            .background(Capsule(style: .continuous).fill(stage.surface))
                            .overlay(Capsule(style: .continuous).strokeBorder(stage.hairline, lineWidth: 0.65))
                            .fixedSize(horizontal: true, vertical: false)
                    }

                    if locked {
                        Image(systemName: "lock.fill")
                            .font(.system(size: 10, weight: .semibold))
                            .foregroundColor(stage.inkTertiary)
                            .accessibilityLabel("系统受保护")
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)

                // Aligned CPU + RAM metrics (active sort dimension highlighted)
                HStack(spacing: 10) {
                    HStack(spacing: 3) {
                        if highCPU {
                            Image(systemName: "flame.fill")
                                .font(.system(size: 10, weight: .semibold))
                                .foregroundColor(stage.danger)
                        }
                        Text(DinggaoProcessFormat.cpu(cpu))
                            .font(.system(size: 12.5, weight: byMemory ? .medium : .semibold, design: .monospaced))
                            .monospacedDigit()
                            .foregroundColor(highCPU ? stage.danger : (byMemory ? stage.inkSecondary : stage.focalAccent))
                            .lineLimit(1)
                            .fixedSize(horizontal: true, vertical: false)
                    }
                    .frame(minWidth: 46, alignment: .trailing)

                    Text(DinggaoProcessFormat.memory(mb: memMb))
                        .font(.system(size: 12.5, weight: byMemory ? .semibold : .medium, design: .monospaced))
                        .monospacedDigit()
                        .foregroundColor(byMemory ? stage.focalAccent : stage.inkSecondary)
                        .lineLimit(1)
                        .fixedSize(horizontal: true, vertical: false)
                        .frame(minWidth: 58, alignment: .trailing)
                }

                Image(systemName: "chevron.right")
                    .font(.system(size: 10, weight: .semibold))
                    .foregroundColor(stage.inkTertiary)
                    .accessibilityHidden(true)
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 10)
            .frame(minHeight: 50)

            // Bottom relative load hairline
            GeometryReader { geo in
                let w = max(1, geo.size.width)
                ZStack(alignment: .leading) {
                    Rectangle().fill(stage.hairline.opacity(0.45))
                    Rectangle()
                        .fill(
                            LinearGradient(
                                colors: highCPU
                                    ? [stage.danger.opacity(0.85), stage.danger]
                                    : [stage.focalDeep, stage.focalAccent],
                                startPoint: .leading,
                                endPoint: .trailing
                            )
                        )
                        .frame(width: max(barRatio > 0.005 ? 3 : 0, w * CGFloat(barRatio)))
                }
            }
            .frame(height: 2.5)
            .padding(.horizontal, 12)
            .padding(.bottom, 5)
        }
        .background(
            shape.fill(
                highCPU
                    ? (stage.isDark ? stage.elevatedSurface : stage.surface)
                    : stage.insetSurface
            )
        )
        .overlay(
            shape.strokeBorder(
                highCPU ? stage.danger.opacity(stage.isDark ? 0.42 : 0.30) : stage.hairline,
                lineWidth: highCPU ? 0.9 : 0.75
            )
        )
        .contentShape(shape)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(title)
        .accessibilityValue(
            [
                "CPU \(DinggaoProcessFormat.cpu(cpu))",
                "内存 \(DinggaoProcessFormat.memory(mb: memMb))",
                count > 1 ? "\(count) 个进程" : "",
                locked ? "受保护" : "",
            ]
            .filter { !$0.isEmpty }
            .joined(separator: "，")
        )
        .accessibilityAddTraits(.isButton)
        .accessibilityHint("点按查看进程实例")
    }
}
