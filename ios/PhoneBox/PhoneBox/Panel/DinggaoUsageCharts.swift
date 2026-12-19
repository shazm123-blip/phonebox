import PhoneBoxKit
import SwiftUI

// MARK: - Calibrated Dinggao × Apple HIG Instrument Series Palette

enum DinggaoUsagePalette {
    static func seriesColor(for family: DinggaoUsageFamily, in stage: DinggaoStage) -> Color {
        if stage.isDark {
            switch family {
            case .antigravity: return stage.increasedContrast ? Color(panelHex: "7DD3FC") : Color(panelHex: "38BDF8")
            case .codex:       return stage.increasedContrast ? Color(panelHex: "A5B4FC") : Color(panelHex: "818CF8")
            case .plugin:      return stage.increasedContrast ? Color(panelHex: "6EE7B7") : Color(panelHex: "34D399")
            case .claude:      return stage.increasedContrast ? Color(panelHex: "FDBA74") : Color(panelHex: "FB923C")
            case .pi:          return stage.increasedContrast ? Color(panelHex: "CBD5E1") : Color(panelHex: "94A3B8")
            }
        } else {
            switch family {
            case .antigravity: return stage.increasedContrast ? Color(panelHex: "1D4ED8") : Color(panelHex: "2563EB")
            case .codex:       return stage.increasedContrast ? Color(panelHex: "4338CA") : Color(panelHex: "6366F1")
            case .plugin:      return stage.increasedContrast ? Color(panelHex: "047857") : Color(panelHex: "059669")
            case .claude:      return stage.increasedContrast ? Color(panelHex: "C2410C") : Color(panelHex: "EA580C")
            case .pi:          return stage.increasedContrast ? Color(panelHex: "334155") : Color(panelHex: "64748B")
            }
        }
    }

    static func externalPillForeground(in stage: DinggaoStage) -> Color {
        if stage.isDark {
            return stage.increasedContrast ? Color(panelHex: "C7D2FE") : Color(panelHex: "A5B4FC")
        }
        return stage.increasedContrast ? Color(panelHex: "312E81") : Color(panelHex: "4338CA")
    }

    static func externalPillBackground(in stage: DinggaoStage) -> Color {
        stage.isDark ? Color(panelHex: "818CF8").opacity(0.14) : Color(panelHex: "6366F1").opacity(0.09)
    }

    static func externalPillBorder(in stage: DinggaoStage) -> Color {
        stage.isDark ? Color(panelHex: "818CF8").opacity(0.34) : Color(panelHex: "6366F1").opacity(0.24)
    }

    static func okForeground(in stage: DinggaoStage) -> Color {
        if stage.isDark {
            return stage.increasedContrast ? Color(panelHex: "6EE7B7") : Color(panelHex: "34D399")
        }
        return stage.increasedContrast ? Color(panelHex: "065F46") : Color(panelHex: "047857")
    }

    static func heatmapColor(level: Int, in stage: DinggaoStage) -> Color {
        let clamped = min(4, max(0, level))
        if stage.isDark {
            switch clamped {
            case 0: return Color(panelHex: "121722")
            case 1: return Color(panelHex: "0E3349")
            case 2: return Color(panelHex: "11587D")
            case 3: return Color(panelHex: "1E88BE")
            default: return stage.increasedContrast ? Color(panelHex: "7DD3FC") : Color(panelHex: "38BDF8")
            }
        } else {
            switch clamped {
            case 0: return Color(panelHex: "EBEEF4")
            case 1: return Color(panelHex: "BFDBFE")
            case 2: return Color(panelHex: "60A5FA")
            case 3: return Color(panelHex: "3B82F6")
            default: return Color(panelHex: "1D4ED8")
            }
        }
    }
}

// MARK: - 60-Minute Live Optical Sparkline (Card 1)

struct DinggaoUsageSparkline60m: View {
    let samples: [Double]
    let isActive: Bool

    @Environment(\.dinggaoStage) private var stage

    var body: some View {
        Canvas { context, size in
            guard size.width > 12, size.height > 8 else { return }
            let vals = samples.count >= 2 ? samples : Array(repeating: 0.0, count: 30)
            let peak = max(1.0, vals.filter(\.isFinite).max() ?? 1.0) * 1.12
            let padX: CGFloat = 4
            let padT: CGFloat = 5
            let padB: CGFloat = 4
            let plotW = max(1, size.width - padX * 2)
            let plotH = max(1, size.height - padT - padB)

            // Midline guide
            let midY = padT + plotH * 0.5
            var guide = Path()
            guide.move(to: CGPoint(x: padX, y: midY))
            guide.addLine(to: CGPoint(x: size.width - padX, y: midY))
            context.stroke(
                guide,
                with: .color(stage.hairline),
                style: StrokeStyle(lineWidth: 0.8, dash: [2, 3])
            )

            let count = vals.count
            let pts: [CGPoint] = vals.enumerated().map { idx, raw in
                let v = raw.isFinite ? max(0, raw) : 0
                let x = padX + CGFloat(idx) / CGFloat(max(1, count - 1)) * plotW
                let y = padT + plotH * CGFloat(1.0 - min(1.0, v / peak))
                return CGPoint(x: x, y: y)
            }
            guard let first = pts.first, let last = pts.last else { return }

            var line = Path()
            line.move(to: first)
            if pts.count > 2 {
                for i in 1..<(pts.count - 1) {
                    let mid = CGPoint(x: (pts[i].x + pts[i + 1].x) * 0.5, y: (pts[i].y + pts[i + 1].y) * 0.5)
                    line.addQuadCurve(to: mid, control: pts[i])
                }
            }
            line.addLine(to: last)

            let accent = isActive ? stage.focalAccent : stage.inkSecondary.opacity(0.65)

            // Gradient area under curve
            var area = line
            area.addLine(to: CGPoint(x: last.x, y: size.height - padB))
            area.addLine(to: CGPoint(x: first.x, y: size.height - padB))
            area.closeSubpath()
            context.fill(
                area,
                with: .linearGradient(
                    Gradient(colors: [accent.opacity(stage.isDark ? 0.28 : 0.20), accent.opacity(0.01)]),
                    startPoint: CGPoint(x: 0, y: padT),
                    endPoint: CGPoint(x: 0, y: size.height - padB)
                )
            )

            // Primary optical beam stroke
            context.stroke(
                line,
                with: .color(accent),
                style: StrokeStyle(lineWidth: 1.9, lineCap: .round, lineJoin: .round)
            )

            // Live endpoint beacon
            let haloRect = CGRect(x: last.x - 5.5, y: last.y - 5.5, width: 11, height: 11)
            context.fill(Path(ellipseIn: haloRect), with: .color(accent.opacity(isActive ? 0.24 : 0.12)))
            let dotRect = CGRect(x: last.x - 2.8, y: last.y - 2.8, width: 5.6, height: 5.6)
            context.fill(Path(ellipseIn: dotRect), with: .color(accent))
            context.stroke(Path(ellipseIn: dotRect), with: .color(stage.surface), lineWidth: 1.3)
        }
        .accessibilityHidden(true)
    }
}

// MARK: - Stacked Daily / Hourly Token Bar Chart with Optical Scrub Scanner

struct DinggaoUsageStackedBarChart: View {
    let columns: [DinggaoUsageBarColumn]
    let ceiling: Int64
    let isHourly: Bool
    @Binding var scrubbedIndex: Int?

    @Environment(\.dinggaoStage) private var stage
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var a11yOffset = 0
    @State private var isDragging = false
    @State private var didMoveDuringDrag = false
    @State private var pinnedBeforeDrag: Int?
    @State private var autoHideTask: Task<Void, Never>?

    private func scheduleAutoHide() {
        autoHideTask?.cancel()
        autoHideTask = Task { @MainActor in
            try? await Task.sleep(nanoseconds: 3_200_000_000)
            guard !Task.isCancelled else { return }
            if reduceMotion {
                scrubbedIndex = nil
            } else {
                withAnimation(.easeOut(duration: 0.2)) { scrubbedIndex = nil }
            }
        }
    }

    private var activeIndex: Int? {
        if let idx = scrubbedIndex, columns.indices.contains(idx) { return idx }
        if a11yOffset > 0, columns.count > a11yOffset { return columns.count - 1 - a11yOffset }
        return nil
    }

    private func xTickIndices(count: Int) -> Set<Int> {
        guard count > 1 else { return count == 1 ? [0] : [] }
        if count <= 8 { return Set(0..<count) }
        if count == 24 { return [0, 4, 8, 12, 16, 20, 23] }
        let stride = max(1, (count - 1) / 5)
        var out: Set<Int> = [0, count - 1]
        var i = stride
        while i < count - 2 {
            out.insert(i)
            i += stride
        }
        return out
    }

    var body: some View {
        GeometryReader { geo in
            let trailingAxisW: CGFloat = 46
            let padL: CGFloat = 2
            let padT: CGFloat = 10
            let padB: CGFloat = 20
            let plotW = max(1, geo.size.width - padL - trailingAxisW)
            let plotH = max(1, geo.size.height - padT - padB)
            let safeCeiling = max(1, ceiling)
            let ticks = xTickIndices(count: columns.count)

            ZStack(alignment: .topLeading) {
                Canvas { context, size in
                    guard size.width > 40, size.height > 32 else { return }

                    // 1. Horizontal gridlines & trailing Y-axis labels (Apple HIG charts.md)
                    let divisions = plotH < 66 ? 2 : 4
                    for step in 0...divisions {
                        let frac = Double(step) / Double(divisions)
                        let y = padT + plotH * CGFloat(1.0 - frac)
                        var gridLine = Path()
                        gridLine.move(to: CGPoint(x: padL, y: y))
                        gridLine.addLine(to: CGPoint(x: padL + plotW, y: y))
                        context.stroke(
                            gridLine,
                            with: .color(stage.hairline),
                            style: StrokeStyle(lineWidth: 0.9, dash: step == 0 ? [] : [2, 3])
                        )
                        let val = Int64((Double(safeCeiling) * frac).rounded())
                        let txt = Text(DinggaoUsageFormat.axisTokens(val))
                            .font(.system(size: 12, weight: .medium, design: .monospaced))
                            .foregroundColor(stage.inkTertiary)
                        context.draw(
                            context.resolve(txt),
                            at: CGPoint(x: size.width - 1, y: y),
                            anchor: .trailing
                        )
                    }

                    guard !columns.isEmpty else { return }
                    let slotW = plotW / CGFloat(columns.count)
                    let barW = min(28, max(4.5, slotW * (columns.count <= 10 ? 0.50 : 0.64)))
                    let segGap: CGFloat = 1.5

                    // 2. Optical vertical scanner column when scrubbed
                    if let hl = activeIndex, columns.indices.contains(hl) {
                        let hx = padL + (CGFloat(hl) + 0.5) * slotW
                        let haloW = max(barW + 4, slotW * 0.94)
                        let haloRect = CGRect(x: hx - haloW * 0.5, y: padT - 4, width: haloW, height: plotH + 4)
                        context.fill(
                            Path(roundedRect: haloRect, cornerRadius: 4),
                            with: .color(stage.focalAccent.opacity(stage.isDark ? 0.11 : 0.08))
                        )
                        var beam = Path()
                        beam.move(to: CGPoint(x: hx, y: padT - 4))
                        beam.addLine(to: CGPoint(x: hx, y: padT + plotH))
                        context.stroke(
                            beam,
                            with: .color(stage.focalAccent.opacity(0.75)),
                            style: StrokeStyle(lineWidth: 1.2, dash: [3, 2.5])
                        )
                    }

                    // 3. Stacked bar marks with 1.5pt visual separation between contiguous slices
                    for (idx, col) in columns.enumerated() {
                        let cx = padL + (CGFloat(idx) + 0.5) * slotW
                        let x = cx - barW * 0.5
                        let isHL = activeIndex == idx
                        let opacity: Double = (activeIndex == nil || isHL) ? 1.0 : 0.72
                        var curY = padT + plotH

                        let nonZero = col.slices.filter { $0.tokens > 0 }
                        for (pos, slice) in nonZero.enumerated() {
                            let rawH = CGFloat(Double(slice.tokens) / Double(safeCeiling)) * plotH
                            let h = max(2.2, rawH)
                            let drawH = max(1.5, h - (pos > 0 ? segGap : 0))
                            let yTop = max(padT, curY - drawH)
                            let actualH = max(1.2, curY - yTop)
                            let isTop = pos == nonZero.count - 1
                            let color = DinggaoUsagePalette.seriesColor(for: slice.family, in: stage).opacity(opacity)

                            let rect = CGRect(x: x, y: yTop, width: barW, height: actualH)
                            if isTop {
                                let r = min(3.0, barW * 0.45, actualH * 0.5)
                                context.fill(topRoundedPath(rect: rect, radius: r), with: .color(color))
                            } else {
                                context.fill(Path(roundedRect: rect, cornerRadius: 1.0), with: .color(color))
                            }
                            curY = yTop - segGap
                            if curY <= padT { break }
                        }

                        if isHL {
                            let totH = CGFloat(min(1.0, Double(col.total) / Double(safeCeiling))) * plotH
                            let by = max(padT + 3, padT + plotH - totH - 6)
                            let dot = CGRect(x: cx - 3.2, y: by - 3.2, width: 6.4, height: 6.4)
                            context.fill(Path(ellipseIn: dot), with: .color(stage.focalAccent))
                            context.stroke(Path(ellipseIn: dot), with: .color(stage.surface), lineWidth: 1.4)
                        }

                        // 4. Sparse X-axis labels
                        if ticks.contains(idx) {
                            let isLast = idx == columns.count - 1
                            let labelTxt = Text(col.axisLabel)
                                .font(.system(size: 12, weight: isLast ? .semibold : .medium, design: .monospaced))
                                .foregroundColor(isLast ? stage.inkSecondary : stage.inkTertiary)
                            let anchor: UnitPoint = idx == 0 ? .leading : (isLast ? .trailing : .center)
                            let tx = idx == 0 ? x : (isLast ? x + barW : cx)
                            context.draw(
                                context.resolve(labelTxt),
                                at: CGPoint(x: tx, y: size.height - 8),
                                anchor: anchor
                            )
                        }
                    }
                }
                .contentShape(Rectangle())
                .gesture(
                    DragGesture(minimumDistance: 0)
                        .onChanged { value in
                            guard !columns.isEmpty else { return }
                            autoHideTask?.cancel()
                            if !isDragging {
                                isDragging = true
                                didMoveDuringDrag = false
                                pinnedBeforeDrag = scrubbedIndex
                            } else if abs(value.translation.width) > 6 || abs(value.translation.height) > 6 {
                                didMoveDuringDrag = true
                            }
                            let rel = (value.location.x - padL) / plotW
                            let idx = Int(floor(rel * CGFloat(columns.count)))
                            let clamped = min(columns.count - 1, max(0, idx))
                            if scrubbedIndex != clamped {
                                scrubbedIndex = clamped
                            }
                        }
                        .onEnded { _ in
                            let wasTap = !didMoveDuringDrag
                            let prev = pinnedBeforeDrag
                            isDragging = false
                            didMoveDuringDrag = false
                            pinnedBeforeDrag = nil
                            if wasTap, prev != nil, prev == scrubbedIndex {
                                autoHideTask?.cancel()
                                if reduceMotion {
                                    scrubbedIndex = nil
                                } else {
                                    withAnimation(.easeOut(duration: 0.16)) { scrubbedIndex = nil }
                                }
                            } else if scrubbedIndex != nil {
                                scheduleAutoHide()
                            }
                        }
                )
                .reservesPanelDrag()
                .onDisappear { autoHideTask?.cancel() }
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(isHourly ? "今日每小时 Token 消耗柱状图" : "每日 Token 消耗堆叠柱状图")
        .accessibilityValue(accessibilitySummary)
        .modifier(PanelHistoryAccessibility(sampleCount: columns.count, offset: $a11yOffset))
    }

    private var accessibilitySummary: String {
        if let idx = activeIndex, columns.indices.contains(idx) {
            let c = columns[idx]
            return "\(c.fullLabel)，合计 \(DinggaoUsageFormat.tokens(c.total))，\(c.topSummary)"
        }
        let peak = columns.max { $0.total < $1.total }
        let latest = columns.last
        var parts: [String] = []
        if let latest { parts.append("最近 \(latest.fullLabel) \(DinggaoUsageFormat.tokens(latest.total))") }
        if let peak, peak.total > 0 { parts.append("峰值 \(peak.fullLabel) \(DinggaoUsageFormat.tokens(peak.total))") }
        return parts.isEmpty ? "暂无消耗记录" : parts.joined(separator: "，")
    }

    private func topRoundedPath(rect: CGRect, radius: CGFloat) -> Path {
        var p = Path()
        let r = min(radius, rect.width * 0.5, rect.height)
        p.move(to: CGPoint(x: rect.minX, y: rect.maxY))
        p.addLine(to: CGPoint(x: rect.minX, y: rect.minY + r))
        p.addQuadCurve(to: CGPoint(x: rect.minX + r, y: rect.minY), control: CGPoint(x: rect.minX, y: rect.minY))
        p.addLine(to: CGPoint(x: rect.maxX - r, y: rect.minY))
        p.addQuadCurve(to: CGPoint(x: rect.maxX, y: rect.minY + r), control: CGPoint(x: rect.maxX, y: rect.minY))
        p.addLine(to: CGPoint(x: rect.maxX, y: rect.maxY))
        p.closeSubpath()
        return p
    }
}

// MARK: - 26/31-Week Activity Heatmap Grid

struct DinggaoUsageHeatmapView: View {
    let cells: [DinggaoUsageHeatmapCell]
    @Binding var selectedCell: DinggaoUsageHeatmapCell?

    @Environment(\.dinggaoStage) private var stage
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var isDragging = false
    @State private var didMoveDuringDrag = false
    @State private var pinnedBeforeDragID: String?
    @State private var autoHideTask: Task<Void, Never>?

    private func scheduleAutoHide() {
        autoHideTask?.cancel()
        autoHideTask = Task { @MainActor in
            try? await Task.sleep(nanoseconds: 3_200_000_000)
            guard !Task.isCancelled else { return }
            if reduceMotion {
                selectedCell = nil
            } else {
                withAnimation(.easeOut(duration: 0.2)) { selectedCell = nil }
            }
        }
    }

    private var weekColumns: [[DinggaoUsageHeatmapCell?]] {
        guard !cells.isEmpty else { return [] }
        var cols: [[DinggaoUsageHeatmapCell?]] = []
        var cur: [DinggaoUsageHeatmapCell?] = Array(repeating: nil, count: 7)
        for (idx, cell) in cells.enumerated() {
            let wd = min(6, max(0, cell.weekday))
            if idx > 0 && wd == 0 {
                cols.append(cur)
                cur = Array(repeating: nil, count: 7)
            }
            cur[wd] = cell
        }
        cols.append(cur)
        return cols
    }

    var body: some View {
        let cols = weekColumns
        GeometryReader { geo in
            let leftW: CGFloat = 20
            let topH: CGFloat = 16
            let weeks = max(1, cols.count)
            let availW = max(1, geo.size.width - leftW)
            let availH = max(1, geo.size.height - topH)
            let gapY: CGFloat = availH < 70 ? 2 : 2.8
            let maxCellFromH = (availH - 6 * gapY) / 7.0
            let maxCellFromW = (availW - CGFloat(max(0, weeks - 1)) * 2.5) / CGFloat(weeks)
            let cellSize = max(2, min(13.0, min(maxCellFromH, maxCellFromW)))
            let cellWidth = min(28, max(cellSize, maxCellFromW))
            let gapX: CGFloat = weeks > 1 ? min(4, max(1.8, (availW - CGFloat(weeks) * cellWidth) / CGFloat(weeks - 1))) : 0
            let stepX = cellWidth + gapX
            let stepY = cellSize + gapY

            Canvas { context, _ in
                // Month labels (first week where month changes, avoiding tight collisions)
                var lastMonth = -1
                var lastLabelX: CGFloat = -40
                for (wi, col) in cols.enumerated() {
                    guard let sample = col.compactMap({ $0 }).first else { continue }
                    if sample.month != lastMonth {
                        let x = min(geo.size.width - 28, leftW + CGFloat(wi) * stepX)
                        if x - lastLabelX >= 34 {
                            let label = Text("\(sample.month)月")
                                .font(.system(size: 11, weight: .medium))
                                .foregroundColor(stage.inkTertiary)
                            context.draw(context.resolve(label), at: CGPoint(x: x, y: 6), anchor: .leading)
                            lastLabelX = x
                        }
                        lastMonth = sample.month
                    }
                }

                // Weekday ticks (Mon / Wed / Fri)
                for (di, text) in [(0, "一"), (2, "三"), (4, "五")] {
                    let y = topH + CGFloat(di) * stepY + cellSize * 0.5
                    let label = Text(text)
                        .font(.system(size: 11, weight: .medium))
                        .foregroundColor(stage.inkTertiary)
                    context.draw(context.resolve(label), at: CGPoint(x: 0, y: y), anchor: .leading)
                }

                // Heatmap cells
                let corner = min(2.6, cellSize * 0.22)
                for (wi, col) in cols.enumerated() {
                    for di in 0..<7 {
                        guard let cell = col[di] else { continue }
                        let x = leftW + CGFloat(wi) * stepX
                        let y = topH + CGFloat(di) * stepY
                        let rect = CGRect(x: x, y: y, width: cellWidth, height: cellSize)
                        let path = Path(roundedRect: rect, cornerRadius: corner)
                        context.fill(path, with: .color(DinggaoUsagePalette.heatmapColor(level: cell.level, in: stage)))
                        if selectedCell?.id == cell.id {
                            context.stroke(path, with: .color(stage.focalAccent), lineWidth: 1.5)
                        } else if cell.isToday {
                            context.stroke(path, with: .color(stage.inkPrimary), lineWidth: 1.2)
                        }
                    }
                }
            }
            .contentShape(Rectangle())
            .gesture(
                DragGesture(minimumDistance: 0)
                    .onChanged { value in
                        autoHideTask?.cancel()
                        if !isDragging {
                            isDragging = true
                            didMoveDuringDrag = false
                            pinnedBeforeDragID = selectedCell?.id
                        } else if abs(value.translation.width) > 6 || abs(value.translation.height) > 6 {
                            didMoveDuringDrag = true
                        }
                        let wi = Int(floor((value.location.x - leftW) / max(1, stepX)))
                        let di = Int(floor((value.location.y - topH) / max(1, stepY)))
                        if cols.indices.contains(wi), (0..<7).contains(di), let hit = cols[wi][di] {
                            if selectedCell?.id != hit.id { selectedCell = hit }
                        }
                    }
                    .onEnded { _ in
                        let wasTap = !didMoveDuringDrag
                        let prevID = pinnedBeforeDragID
                        isDragging = false
                        didMoveDuringDrag = false
                        pinnedBeforeDragID = nil
                        if wasTap, prevID != nil, prevID == selectedCell?.id {
                            autoHideTask?.cancel()
                            if reduceMotion {
                                selectedCell = nil
                            } else {
                                withAnimation(.easeOut(duration: 0.16)) { selectedCell = nil }
                            }
                        } else if selectedCell != nil {
                            scheduleAutoHide()
                        }
                    }
            )
            .reservesPanelDrag()
            .onDisappear { autoHideTask?.cancel() }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("AI 活跃热力图")
        .accessibilityValue("近 \(cols.count) 周共 \(cells.filter { $0.tokens > 0 }.count) 个活跃日")
    }
}
