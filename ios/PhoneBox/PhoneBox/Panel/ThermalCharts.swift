import PhoneBoxKit
import SwiftUI

// MARK: - Fanito Frosted Glass Theme (Dark & Light Editions)

struct ThermalGlassPalette: Equatable {
    let isDark: Bool
    let reduceTransparency: Bool
    let increasedContrast: Bool

    var backdropTop: Color {
        isDark ? Color(panelHex: "1B2A38") : Color(panelHex: "E6EFF7")
    }
    var backdropMid: Color {
        isDark ? Color(panelHex: "14212E") : Color(panelHex: "DCE7F3")
    }
    var backdropBottom: Color {
        isDark ? Color(panelHex: "0D1620") : Color(panelHex: "EEF3F8")
    }
    var backdropGlowA: Color {
        isDark ? Color(panelHex: "2C4D66").opacity(0.46) : Color(panelHex: "93C5FD").opacity(0.28)
    }
    var backdropGlowB: Color {
        isDark ? Color(panelHex: "1F3C54").opacity(0.42) : Color(panelHex: "BAE6FD").opacity(0.32)
    }

    var shellFill: Color {
        if reduceTransparency {
            return isDark ? Color(panelHex: "182430") : Color(panelHex: "F6F9FC")
        }
        return isDark ? Color(panelHex: "1A2835").opacity(0.72) : Color.white.opacity(0.74)
    }

    var insetFill: Color {
        if reduceTransparency {
            return isDark ? Color(panelHex: "223242") : Color(panelHex: "E8EFF6")
        }
        return isDark ? Color.white.opacity(0.06) : Color(panelHex: "0F172A").opacity(0.048)
    }

    var pillActiveFill: Color {
        if reduceTransparency {
            return isDark ? Color(panelHex: "374B5E") : Color.white
        }
        return isDark ? Color.white.opacity(increasedContrast ? 0.28 : 0.20) : Color.white.opacity(0.92)
    }

    var borderTop: Color {
        let a: Double = increasedContrast ? 0.34 : 0.18
        return isDark ? Color.white.opacity(a) : Color.white.opacity(0.95)
    }

    var borderEdge: Color {
        let a: Double = increasedContrast ? 0.24 : 0.10
        return isDark ? Color.white.opacity(a) : Color(panelHex: "0F172A").opacity(a)
    }

    var divider: Color {
        let a: Double = increasedContrast ? 0.18 : 0.08
        return isDark ? Color.white.opacity(a) : Color(panelHex: "0F172A").opacity(a)
    }

    var inkPrimary: Color {
        isDark ? Color.white : Color(panelHex: "0F172A")
    }

    var inkSecondary: Color {
        if increasedContrast {
            return isDark ? Color(panelHex: "D8E2EC") : Color(panelHex: "1E293B")
        }
        return isDark ? Color(panelHex: "B2C1D0") : Color(panelHex: "475569")
    }

    var inkTertiary: Color {
        if increasedContrast {
            return inkSecondary
        }
        return isDark ? Color(panelHex: "7F93A6") : Color(panelHex: "64748B")
    }

    var trackFill: Color {
        isDark ? Color.white.opacity(0.12) : Color(panelHex: "0F172A").opacity(0.09)
    }

    var trackFillMuted: Color {
        isDark ? Color.white.opacity(0.07) : Color(panelHex: "0F172A").opacity(0.055)
    }

    var chartCpuStroke: Color {
        isDark ? Color.white : Color(panelHex: "0F172A")
    }

    var chartGpuStroke: Color {
        isDark ? Color.white.opacity(0.56) : Color(panelHex: "475569").opacity(0.72)
    }

    var chartSsdStroke: Color {
        isDark ? Color.white.opacity(0.46) : Color(panelHex: "475569").opacity(0.62)
    }

    var chartBatStroke: Color {
        isDark ? Color.white.opacity(0.42) : Color(panelHex: "64748B").opacity(0.62)
    }

    var fanBarActive: Color {
        isDark ? Color.white.opacity(0.62) : Color(panelHex: "1E293B").opacity(0.58)
    }

    var fanBarIdle: Color {
        isDark ? Color.white.opacity(0.18) : Color(panelHex: "0F172A").opacity(0.14)
    }

    var pCoreFill: Color {
        isDark ? Color.white.opacity(0.92) : Color(panelHex: "0F172A").opacity(0.88)
    }

    var eCoreFill: Color {
        isDark ? Color.white.opacity(0.42) : Color(panelHex: "475569").opacity(0.55)
    }

    var memActive: Color {
        isDark ? Color.white.opacity(0.92) : Color(panelHex: "0F172A").opacity(0.86)
    }

    var memCompressed: Color {
        isDark ? Color.white.opacity(0.42) : Color(panelHex: "475569").opacity(0.45)
    }

    var memCached: Color {
        isDark ? Color.white.opacity(0.20) : Color(panelHex: "64748B").opacity(0.22)
    }

    var memFree: Color {
        isDark ? Color.white.opacity(0.09) : Color(panelHex: "0F172A").opacity(0.08)
    }

    var statusDotColor: Color {
        isDark ? Color.white.opacity(0.65) : Color(panelHex: "475569")
    }

    func statusTint(_ level: ThermalStatusLevel) -> Color {
        switch level {
        case .cool: return isDark ? Color(panelHex: "93C5FD") : Color(panelHex: "0284C7")
        case .normal: return inkSecondary
        case .warm: return isDark ? Color(panelHex: "FCD34D") : Color(panelHex: "B45309")
        case .hot: return isDark ? Color(panelHex: "FCA5A5") : Color(panelHex: "DC2626")
        }
    }
}

// MARK: - Animated Turbine Fan Rotor Glyph

struct ThermalFanRotorIcon: View {
    let rpm: Double
    let maxRpm: Double
    let palette: ThermalGlassPalette
    let reduceMotion: Bool
    var size: CGFloat = 34

    var body: some View {
        let spinning = rpm > 60 && !reduceMotion
        if spinning {
            TimelineView(.animation(minimumInterval: 1.0 / 30.0)) { timeline in
                let rps = max(0.35, min(3.2, (rpm / max(1500, maxRpm)) * 2.8))
                let angle = (timeline.date.timeIntervalSinceReferenceDate * rps * 360.0)
                    .truncatingRemainder(dividingBy: 360.0)
                rotorCanvas(angleDegrees: angle)
            }
            .frame(width: size, height: size)
        } else {
            rotorCanvas(angleDegrees: 0)
                .frame(width: size, height: size)
        }
    }

    private func rotorCanvas(angleDegrees: Double) -> some View {
        Canvas { ctx, sz in
            let center = CGPoint(x: sz.width / 2, y: sz.height / 2)
            let radius = min(sz.width, sz.height) / 2 - 1
            let ringRect = CGRect(
                x: center.x - radius, y: center.y - radius,
                width: radius * 2, height: radius * 2
            )

            // Outer housing
            ctx.fill(
                Path(ellipseIn: ringRect),
                with: .color(palette.isDark ? Color.black.opacity(0.45) : Color(panelHex: "CBD5E1").opacity(0.55))
            )
            ctx.stroke(
                Path(ellipseIn: ringRect),
                with: .color(palette.inkPrimary.opacity(palette.isDark ? 0.32 : 0.25)),
                lineWidth: 1.25
            )

            // 7 sculpted turbine blades
            let blades = 7
            let baseRad = angleDegrees * .pi / 180.0
            let innerR = radius * 0.28
            let outerR = radius * 0.86
            let bladeFill = palette.isDark
                ? Color.white.opacity(rpm > 0 ? 0.86 : 0.48)
                : Color(panelHex: "1E293B").opacity(rpm > 0 ? 0.80 : 0.42)

            for i in 0..<blades {
                let a0 = baseRad + Double(i) * (2.0 * .pi / Double(blades))
                let a1 = a0 + 0.56
                let aCtrl = a0 + 0.34
                let p0 = CGPoint(x: center.x + CGFloat(cos(a0)) * innerR, y: center.y + CGFloat(sin(a0)) * innerR)
                let p1 = CGPoint(x: center.x + CGFloat(cos(a0 + 0.14)) * outerR, y: center.y + CGFloat(sin(a0 + 0.14)) * outerR)
                let p2 = CGPoint(x: center.x + CGFloat(cos(a1)) * outerR, y: center.y + CGFloat(sin(a1)) * outerR)
                let p3 = CGPoint(x: center.x + CGFloat(cos(a1 - 0.12)) * innerR, y: center.y + CGFloat(sin(a1 - 0.12)) * innerR)
                let ctrl = CGPoint(x: center.x + CGFloat(cos(aCtrl)) * (outerR * 1.03), y: center.y + CGFloat(sin(aCtrl)) * (outerR * 1.03))

                var path = Path()
                path.move(to: p0)
                path.addLine(to: p1)
                path.addQuadCurve(to: p2, control: ctrl)
                path.addLine(to: p3)
                path.closeSubpath()
                ctx.fill(path, with: .color(bladeFill))
            }

            // Center hub cap
            let hubR = radius * 0.28
            let hubRect = CGRect(x: center.x - hubR, y: center.y - hubR, width: hubR * 2, height: hubR * 2)
            ctx.fill(Path(ellipseIn: hubRect), with: .color(palette.isDark ? Color(panelHex: "2A3A48") : Color(panelHex: "E2E8F0")))
            ctx.stroke(Path(ellipseIn: hubRect), with: .color(palette.inkPrimary.opacity(0.45)), lineWidth: 1.0)
        }
    }
}

// MARK: - Read-Only Fan Progress Track + Target Tick

struct ThermalFanSliderBar: View {
    let actualFraction: Double
    let targetFraction: Double
    let palette: ThermalGlassPalette

    var body: some View {
        GeometryReader { geo in
            let w = max(1, geo.size.width)
            let actualW = CGFloat(min(1, max(0, actualFraction))) * w
            let thumbX = CGFloat(min(1, max(0, targetFraction))) * (w - 4) + 2

            ZStack(alignment: .leading) {
                Capsule(style: .continuous)
                    .fill(palette.trackFill)
                    .frame(height: 5)

                if actualW > 2 {
                    Capsule(style: .continuous)
                        .fill(palette.inkPrimary.opacity(palette.isDark ? 0.72 : 0.68))
                        .frame(width: actualW, height: 5)
                }

                Capsule(style: .continuous)
                    .fill(palette.inkPrimary)
                    .frame(width: 3.5, height: 14)
                    .shadow(color: palette.isDark ? .white.opacity(0.35) : .black.opacity(0.18), radius: 2, x: 0, y: 0)
                    .position(x: thumbX, y: geo.size.height / 2)
            }
        }
        .frame(height: 16)
    }
}

// MARK: - Synchronized Temperature Multi-Line + Fans Histogram Chart

struct ThermalTimelineChartView: View {
    let points: [ThermalSeriesPoint]
    let palette: ThermalGlassPalette
    let chartHeight: CGFloat
    @Binding var scrubbedIndex: Int?

    private var bounds: ThermalTempBounds {
        ThermalTelemetryMath.temperatureBounds(for: points)
    }

    var body: some View {
        let axisWidth: CGFloat = 34
        VStack(spacing: 6) {
            // Top: 4-series Temperature Canvas + Right Y-Axis
            GeometryReader { geo in
                let plotW = max(1, geo.size.width - axisWidth)
                let plotH = max(1, geo.size.height)
                ZStack(alignment: .topLeading) {
                    Canvas { ctx, sz in
                        let pw = max(1, sz.width - axisWidth)
                        let ph = max(1, sz.height)
                        drawTempChart(ctx: &ctx, plotW: pw, plotH: ph, totalW: sz.width)
                    }
                    .contentShape(Rectangle())
                    .gesture(
                        DragGesture(minimumDistance: 0)
                            .onChanged { value in
                                guard !points.isEmpty else { return }
                                let clamped = min(max(0, value.location.x), plotW)
                                let ratio = clamped / plotW
                                let idx = Int((ratio * CGFloat(max(0, points.count - 1))).rounded())
                                scrubbedIndex = min(points.count - 1, max(0, idx))
                            }
                            .onEnded { _ in
                                scrubbedIndex = nil
                            }
                    )
                    .reservesPanelDrag()

                    if let idx = scrubbedIndex, idx >= 0, idx < points.count {
                        let pt = points[idx]
                        let x = points.count > 1
                            ? CGFloat(idx) / CGFloat(points.count - 1) * plotW
                            : plotW
                        scrubBadge(point: pt)
                            .position(
                                x: min(max(92, x), max(92, plotW - 92)),
                                y: min(20, plotH * 0.24)
                            )
                            .allowsHitTesting(false)
                    }
                }
            }
            .frame(height: chartHeight)

            // Bottom aligned: Fans bar histogram + "Fans" label
            HStack(alignment: .bottom, spacing: 0) {
                Canvas { ctx, sz in
                    drawFanBars(ctx: &ctx, size: sz)
                }
                .frame(height: 20)

                Text("Fans")
                    .font(.system(size: 10, weight: .medium))
                    .foregroundColor(palette.inkTertiary)
                    .frame(width: axisWidth, alignment: .trailing)
            }

            // Time axis labels (start / mid / Now — omit duplicate mid label on short history)
            let startTxt = timeTick(at: 0)
            let midTxt = timeTick(at: points.count / 2)
            let showMid = points.count >= 4 && midTxt != startTxt && midTxt != "Now"
            HStack(spacing: 0) {
                HStack {
                    Text(startTxt)
                    Spacer(minLength: 0)
                    if showMid {
                        Text(midTxt)
                        Spacer(minLength: 0)
                    }
                    Text("Now")
                }
                .font(.system(size: 10, weight: .medium).monospacedDigit())
                .foregroundColor(palette.inkTertiary)

                Spacer()
                    .frame(width: axisWidth)
            }
        }
    }

    private func timeTick(at index: Int) -> String {
        guard !points.isEmpty else { return "—" }
        let clamped = min(points.count - 1, max(0, index))
        return ThermalTelemetryMath.formatClockHHMM(points[clamped].timestamp)
    }

    private func scrubBadge(point: ThermalSeriesPoint) -> some View {
        HStack(spacing: 6) {
            Text(ThermalTelemetryMath.formatClockHHMM(point.timestamp))
                .foregroundColor(palette.inkTertiary)
            Text("CPU \(ThermalTelemetryMath.formatTempShort(point.cpu))")
                .foregroundColor(palette.inkPrimary)
            if let g = point.gpu {
                Text("GPU \(ThermalTelemetryMath.formatTempShort(g))")
                    .foregroundColor(palette.inkSecondary)
            }
            if point.fanRpm > 0 {
                Text("\(ThermalTelemetryMath.formatRpm(point.fanRpm)) rpm")
                    .foregroundColor(palette.inkSecondary)
            }
        }
        .font(.system(size: 10, weight: .semibold).monospacedDigit())
        .padding(.horizontal, 8)
        .padding(.vertical, 4)
        .background(
            Capsule(style: .continuous)
                .fill(palette.isDark ? Color(panelHex: "111C26").opacity(0.92) : Color.white.opacity(0.95))
        )
        .overlay(
            Capsule(style: .continuous)
                .strokeBorder(palette.borderTop, lineWidth: 0.8)
        )
    }

    private func yForTemp(_ temp: Double, plotH: CGFloat) -> CGFloat {
        let span = max(1, bounds.maxC - bounds.minC)
        let norm = (temp - bounds.minC) / span
        let topPad: CGFloat = 8
        let botPad: CGFloat = 6
        let usable = max(1, plotH - topPad - botPad)
        return topPad + usable * CGFloat(1.0 - min(1.0, max(0.0, norm)))
    }

    private func drawTempChart(ctx: inout GraphicsContext, plotW: CGFloat, plotH: CGFloat, totalW: CGFloat) {
        // Gridlines & right Y-axis labels
        for tick in bounds.ticks {
            let y = yForTemp(tick, plotH: plotH)
            var grid = Path()
            grid.move(to: CGPoint(x: 0, y: y))
            grid.addLine(to: CGPoint(x: plotW, y: y))
            ctx.stroke(grid, with: .color(palette.divider), lineWidth: 0.75)

            let label = Text("\(Int(tick))°")
                .font(.system(size: 10, weight: .medium).monospacedDigit())
                .foregroundColor(palette.inkTertiary)
            ctx.draw(label, at: CGPoint(x: totalW - 2, y: y), anchor: .trailing)
        }

        guard !points.isEmpty else { return }

        func xAt(_ i: Int) -> CGFloat {
            if points.count <= 1 { return plotW }
            return CGFloat(i) / CGFloat(points.count - 1) * plotW
        }

        func strokeSeries(
            _ extract: (ThermalSeriesPoint) -> Double?,
            color: Color,
            lineWidth: CGFloat,
            dash: [CGFloat] = [],
            drawHeadDot: Bool = false
        ) {
            var path = Path()
            var started = false
            var lastPt: CGPoint?
            for (i, p) in points.enumerated() {
                guard let v = extract(p) else {
                    started = false
                    continue
                }
                let pt = CGPoint(x: xAt(i), y: yForTemp(v, plotH: plotH))
                if !started {
                    path.move(to: pt)
                    started = true
                } else {
                    path.addLine(to: pt)
                }
                lastPt = pt
            }
            if points.count == 1, let only = lastPt {
                path.move(to: CGPoint(x: 0, y: only.y))
                path.addLine(to: only)
            }
            ctx.stroke(
                path,
                with: .color(color),
                style: StrokeStyle(lineWidth: lineWidth, lineCap: .round, lineJoin: .round, dash: dash)
            )
            if drawHeadDot, let tip = lastPt {
                let glowRect = CGRect(x: tip.x - 6, y: tip.y - 6, width: 12, height: 12)
                ctx.fill(Path(ellipseIn: glowRect), with: .color(color.opacity(0.28)))
                let dotRect = CGRect(x: tip.x - 3, y: tip.y - 3, width: 6, height: 6)
                ctx.fill(Path(ellipseIn: dotRect), with: .color(color))
            }
        }

        // Draw back-to-front: Battery (dotted) -> SSD (dashed) -> GPU (thin) -> CPU (bold + glowing head)
        strokeSeries(\.battery, color: palette.chartBatStroke, lineWidth: 1.2, dash: [1.5, 2.5])
        strokeSeries(\.ssd, color: palette.chartSsdStroke, lineWidth: 1.2, dash: [4.5, 3.5])
        strokeSeries(\.gpu, color: palette.chartGpuStroke, lineWidth: 1.25)
        strokeSeries(\.cpu, color: palette.chartCpuStroke, lineWidth: 2.1, drawHeadDot: true)

        // Scrub guide line
        if let idx = scrubbedIndex, idx >= 0, idx < points.count {
            let x = xAt(idx)
            var guide = Path()
            guide.move(to: CGPoint(x: x, y: 0))
            guide.addLine(to: CGPoint(x: x, y: plotH))
            ctx.stroke(guide, with: .color(palette.inkPrimary.opacity(0.45)), style: StrokeStyle(lineWidth: 1, dash: [3, 3]))
        }
    }

    private func drawFanBars(ctx: inout GraphicsContext, size: CGSize) {
        let slots = max(28, min(56, points.count))
        guard slots > 0 else { return }
        let gap: CGFloat = 2.0
        let barW = max(2.0, (size.width - CGFloat(slots - 1) * gap) / CGFloat(slots))
        let peakPct = points.map(\.fanPct).max() ?? 0.0
        let ceiling = max(35.0, min(100.0, peakPct * 1.18))

        for i in 0..<slots {
            let x = CGFloat(i) * (barW + gap)
            let pIndex = points.isEmpty ? -1 : i - (slots - points.count)
            let pct: Double = (pIndex >= 0 && pIndex < points.count) ? points[pIndex].fanPct : 0
            let isScrubbed = scrubbedIndex != nil && pIndex == scrubbedIndex
            let norm = pct > 0 ? max(0.24, min(1.0, pct / ceiling)) : 0.0
            let h = pct > 0 ? max(5.0, CGFloat(norm) * size.height) : 2.5
            let rect = CGRect(x: x, y: size.height - h, width: barW, height: h)
            let fill: Color = isScrubbed
                ? palette.inkPrimary
                : (pct > 0 ? palette.fanBarActive : palette.fanBarIdle)
            ctx.fill(Path(roundedRect: rect, cornerRadius: min(2, barW / 2)), with: .color(fill))
        }
    }
}

// MARK: - 2×3 Hardware Telemetry Micro-Visuals

struct ThermalCpuCoresChart: View {
    let cores: [ThermalCoreInfo]
    let palette: ThermalGlassPalette

    var body: some View {
        Canvas { ctx, sz in
            let list = cores.isEmpty
                ? (0..<12).map { ThermalCoreInfo(index: $0, isPerformance: $0 >= 8, load: 0) }
                : cores
            let n = list.count
            let gap: CGFloat = n > 14 ? 2.5 : 3.5
            let barW = max(3.0, (sz.width - CGFloat(n - 1) * gap) / CGFloat(n))
            let radius = min(2.5, barW / 2)

            for (i, core) in list.enumerated() {
                let x = CGFloat(i) * (barW + gap)
                let bgRect = CGRect(x: x, y: 0, width: barW, height: sz.height)
                ctx.fill(Path(roundedRect: bgRect, cornerRadius: radius), with: .color(palette.trackFillMuted))

                let frac = min(1.0, max(0.0, core.load / 100.0))
                let fillH = frac > 0.01 ? max(3.0, CGFloat(frac) * sz.height) : 2.0
                let fgRect = CGRect(x: x, y: sz.height - fillH, width: barW, height: fillH)
                let fillColor = core.isPerformance ? palette.pCoreFill : palette.eCoreFill
                ctx.fill(Path(roundedRect: fgRect, cornerRadius: radius), with: .color(fillColor))
            }
        }
    }
}

struct ThermalMemoryMatrixChart: View {
    let memory: ThermalMemoryInfo
    let palette: ThermalGlassPalette

    var body: some View {
        Canvas { ctx, sz in
            let cols = 16
            let rows = 2
            let cells = memory.matrixCells(count: cols * rows)
            let hGap: CGFloat = 3.0
            let vGap: CGFloat = 3.5
            let cellW = max(4.0, (sz.width - CGFloat(cols - 1) * hGap) / CGFloat(cols))
            let cellH = max(6.0, (sz.height - CGFloat(rows - 1) * vGap) / CGFloat(rows))
            let r = min(2.5, min(cellW, cellH) * 0.28)

            // Column-major fill matches Fanito's left-to-right memory blocks
            for col in 0..<cols {
                for row in 0..<rows {
                    let idx = col * rows + row
                    let state = idx < cells.count ? cells[idx] : .free
                    let rect = CGRect(
                        x: CGFloat(col) * (cellW + hGap),
                        y: CGFloat(row) * (cellH + vGap),
                        width: cellW,
                        height: cellH
                    )
                    let color: Color
                    switch state {
                    case .active: color = palette.memActive
                    case .compressed: color = palette.memCompressed
                    case .cached: color = palette.memCached
                    case .free: color = palette.memFree
                    }
                    ctx.fill(Path(roundedRect: rect, cornerRadius: r), with: .color(color))
                }
            }
        }
    }
}

struct ThermalNetworkDotsChart: View {
    let historyDown: [Double]
    let historyUp: [Double]
    let palette: ThermalGlassPalette

    var body: some View {
        Canvas { ctx, sz in
            let cols = 22
            let down = ThermalTelemetryMath.normalizedLogSeries(historyDown, count: cols)
            let up = ThermalTelemetryMath.normalizedLogSeries(historyUp, count: cols)
            let stepX = sz.width / CGFloat(cols)
            let dotBase = min(5.0, max(3.2, stepX * 0.56))
            let yDown = sz.height * 0.28
            let yUp = sz.height * 0.72

            for i in 0..<cols {
                let cx = stepX * (CGFloat(i) + 0.5)
                let dVal = down[i]
                let uVal = up[i]

                let dAlpha = dVal > 0 ? (0.28 + dVal * 0.72) : 0.14
                let dDia = dotBase * (dVal > 0 ? CGFloat(0.88 + dVal * 0.22) : 0.85)
                let dRect = CGRect(x: cx - dDia / 2, y: yDown - dDia / 2, width: dDia, height: dDia)
                ctx.fill(Path(ellipseIn: dRect), with: .color(palette.inkPrimary.opacity(dAlpha)))

                let uAlpha = uVal > 0 ? (0.22 + uVal * 0.62) : 0.11
                let uDia = dotBase * (uVal > 0 ? CGFloat(0.84 + uVal * 0.20) : 0.82)
                let uRect = CGRect(x: cx - uDia / 2, y: yUp - uDia / 2, width: uDia, height: uDia)
                ctx.fill(Path(ellipseIn: uRect), with: .color(palette.inkPrimary.opacity(uAlpha)))
            }
        }
    }
}

struct ThermalGpuSparklineChart: View {
    let history: [Double]
    let palette: ThermalGlassPalette

    var body: some View {
        Canvas { ctx, sz in
            let pts = history.isEmpty ? [0.0, 0.0] : (history.count == 1 ? [history[0], history[0]] : history)
            let topPad: CGFloat = 3
            let botPad: CGFloat = 3
            let usableH = max(1, sz.height - topPad - botPad)

            // Subtle baseline
            var base = Path()
            base.move(to: CGPoint(x: 0, y: sz.height - botPad))
            base.addLine(to: CGPoint(x: sz.width, y: sz.height - botPad))
            ctx.stroke(base, with: .color(palette.divider), lineWidth: 0.75)

            var line = Path()
            var area = Path()
            for (i, v) in pts.enumerated() {
                let x = CGFloat(i) / CGFloat(max(1, pts.count - 1)) * sz.width
                let norm = min(1.0, max(0.0, v / 100.0))
                let y = topPad + usableH * CGFloat(1.0 - norm)
                if i == 0 {
                    line.move(to: CGPoint(x: x, y: y))
                    area.move(to: CGPoint(x: x, y: sz.height - botPad))
                    area.addLine(to: CGPoint(x: x, y: y))
                } else {
                    line.addLine(to: CGPoint(x: x, y: y))
                    area.addLine(to: CGPoint(x: x, y: y))
                }
            }
            area.addLine(to: CGPoint(x: sz.width, y: sz.height - botPad))
            area.closeSubpath()

            ctx.fill(
                area,
                with: .linearGradient(
                    Gradient(colors: [palette.inkPrimary.opacity(0.14), palette.inkPrimary.opacity(0.0)]),
                    startPoint: CGPoint(x: 0, y: 0),
                    endPoint: CGPoint(x: 0, y: sz.height)
                )
            )
            ctx.stroke(
                line,
                with: .color(palette.inkPrimary.opacity(0.88)),
                style: StrokeStyle(lineWidth: 1.5, lineCap: .round, lineJoin: .round)
            )
        }
    }
}

struct ThermalStorageWaveChart: View {
    let historyRead: [Double]
    let historyWrite: [Double]
    let palette: ThermalGlassPalette

    var body: some View {
        Canvas { ctx, sz in
            let count = 28
            let pairs = ThermalTelemetryMath.normalizedDiskWaves(
                reads: historyRead,
                writes: historyWrite,
                count: count
            )
            let midY = sz.height * 0.5
            let maxArm = max(4, midY - 2)
            let gap: CGFloat = 2.0
            let barW = max(2.0, (sz.width - CGFloat(count - 1) * gap) / CGFloat(count))

            // Dashed center axis
            var centerLine = Path()
            centerLine.move(to: CGPoint(x: 0, y: midY))
            centerLine.addLine(to: CGPoint(x: sz.width, y: midY))
            ctx.stroke(centerLine, with: .color(palette.divider), style: StrokeStyle(lineWidth: 0.75, dash: [3, 2]))

            for (i, pair) in pairs.enumerated() {
                let x = CGFloat(i) * (barW + gap)
                // Baseline tick
                let tick = CGRect(x: x, y: midY - 1, width: barW, height: 2)
                ctx.fill(Path(roundedRect: tick, cornerRadius: 0.8), with: .color(palette.inkTertiary.opacity(0.45)))

                if pair.read > 0 {
                    let h = max(2.5, CGFloat(pair.read) * maxArm)
                    let rRect = CGRect(x: x, y: midY - h, width: barW, height: h)
                    ctx.fill(Path(roundedRect: rRect, cornerRadius: 1), with: .color(palette.inkPrimary.opacity(0.82)))
                }
                if pair.write > 0 {
                    let h = max(2.5, CGFloat(pair.write) * maxArm)
                    let wRect = CGRect(x: x, y: midY, width: barW, height: h)
                    ctx.fill(Path(roundedRect: wRect, cornerRadius: 1), with: .color(palette.inkSecondary.opacity(0.70)))
                }
            }
        }
    }
}

// MARK: - Power Flow Accretion-Orb Visual (Fanito Signature)

struct ThermalPowerFlowView: View {
    let power: ThermalPowerInfo
    let palette: ThermalGlassPalette
    let reduceMotion: Bool

    var body: some View {
        HStack(alignment: .center, spacing: 4) {
            // Left: Adapter Input
            VStack(spacing: 3) {
                Image(systemName: power.externalConnected ? "powerplug.fill" : "powerplug")
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundColor(power.adapterWatts > 0.5 ? palette.inkPrimary : palette.inkTertiary)
                Text(ThermalTelemetryMath.formatWatts(power.adapterWatts))
                    .font(.system(size: 11, weight: .semibold).monospacedDigit())
                    .foregroundColor(palette.inkSecondary)
                    .lineLimit(1)
                    .fixedSize(horizontal: true, vertical: false)
            }
            .frame(minWidth: 36, alignment: .leading)

            // Center: Luminous Eclipse Orb + Energy Filaments + System Load W
            VStack(spacing: 2) {
                orbCanvas
                    .frame(height: 30)
                Text(ThermalTelemetryMath.formatWatts(power.systemWatts))
                    .font(.system(size: 11.5, weight: .bold).monospacedDigit())
                    .foregroundColor(palette.inkPrimary)
                    .lineLimit(1)
            }
            .frame(maxWidth: .infinity)

            // Right: Battery Flow
            VStack(spacing: 3) {
                Image(systemName: batterySymbol)
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundColor(abs(power.batteryWatts) > 0.5 ? palette.inkPrimary : palette.inkTertiary)
                Text(ThermalTelemetryMath.formatWatts(abs(power.batteryWatts)))
                    .font(.system(size: 11, weight: .semibold).monospacedDigit())
                    .foregroundColor(palette.inkTertiary)
                    .lineLimit(1)
                    .fixedSize(horizontal: true, vertical: false)
            }
            .frame(minWidth: 36, alignment: .trailing)
        }
    }

    private var batterySymbol: String {
        if !power.hasBattery { return "bolt.slash" }
        if power.isCharging { return "battery.100.bolt" }
        let pct = power.batteryPct ?? 50
        if pct >= 85 { return "battery.100" }
        if pct >= 60 { return "battery.75" }
        if pct >= 35 { return "battery.50" }
        return "battery.25"
    }

    @ViewBuilder
    private var orbCanvas: some View {
        if reduceMotion {
            drawOrb(phase: 0)
        } else {
            TimelineView(.animation(minimumInterval: 1.0 / 24.0)) { timeline in
                let phase = timeline.date.timeIntervalSinceReferenceDate * 1.4
                drawOrb(phase: phase)
            }
        }
    }

    private func drawOrb(phase: Double) -> some View {
        Canvas { ctx, sz in
            let center = CGPoint(x: sz.width / 2, y: sz.height / 2)
            let orbR = min(sz.height * 0.42, 12.0)
            let hasLeftFlow = power.adapterWatts > 0.5
            let hasRightFlow = abs(power.batteryWatts) > 0.5

            // Subtle energy stream filaments from adapter -> center orb
            if hasLeftFlow {
                for strand in -2...2 {
                    let spread = CGFloat(strand) * 3.0
                    let wave = CGFloat(sin(phase + Double(strand) * 1.1)) * 2.2
                    var p = Path()
                    p.move(to: CGPoint(x: 0, y: center.y + spread * 0.4))
                    p.addCurve(
                        to: CGPoint(x: center.x - orbR * 0.6, y: center.y + spread * 0.7),
                        control1: CGPoint(x: sz.width * 0.18, y: center.y + spread + wave),
                        control2: CGPoint(x: sz.width * 0.34, y: center.y - spread * 0.5 - wave)
                    )
                    let alpha = strand == 0 ? 0.55 : 0.24
                    ctx.stroke(p, with: .color(palette.inkPrimary.opacity(alpha)), lineWidth: strand == 0 ? 1.1 : 0.75)
                }
            }

            // Right energy stream (if charging or discharging battery)
            if hasRightFlow {
                for strand in -1...1 {
                    let spread = CGFloat(strand) * 3.2
                    let wave = CGFloat(cos(phase + Double(strand) * 1.3)) * 2.0
                    var p = Path()
                    p.move(to: CGPoint(x: center.x + orbR * 0.6, y: center.y + spread * 0.6))
                    p.addCurve(
                        to: CGPoint(x: sz.width, y: center.y + spread * 0.3),
                        control1: CGPoint(x: sz.width * 0.66, y: center.y + spread + wave),
                        control2: CGPoint(x: sz.width * 0.84, y: center.y - spread * 0.4 - wave)
                    )
                    ctx.stroke(p, with: .color(palette.inkPrimary.opacity(strand == 0 ? 0.48 : 0.22)), lineWidth: 0.9)
                }
            } else {
                // Faint idle bridge line
                var idle = Path()
                idle.move(to: CGPoint(x: center.x + orbR, y: center.y))
                idle.addLine(to: CGPoint(x: sz.width, y: center.y))
                ctx.stroke(idle, with: .color(palette.divider), style: StrokeStyle(lineWidth: 0.75, dash: [2, 3]))
            }

            // Accretion halo glow
            let haloRect = CGRect(x: center.x - orbR * 1.9, y: center.y - orbR * 1.2, width: orbR * 3.8, height: orbR * 2.4)
            ctx.fill(
                Path(ellipseIn: haloRect),
                with: .radialGradient(
                    Gradient(colors: [
                        palette.inkPrimary.opacity(palette.isDark ? 0.34 : 0.16),
                        palette.inkPrimary.opacity(0.0),
                    ]),
                    center: center,
                    startRadius: orbR * 0.5,
                    endRadius: orbR * 1.85
                )
            )

            // Outer glowing ring
            let ringRect = CGRect(x: center.x - orbR, y: center.y - orbR, width: orbR * 2, height: orbR * 2)
            ctx.stroke(
                Path(ellipseIn: ringRect),
                with: .color(palette.inkPrimary.opacity(palette.isDark ? 0.82 : 0.70)),
                lineWidth: 1.4
            )

            // Dark singularity core (or obsidian core in light mode)
            let coreR = orbR * 0.64
            let coreRect = CGRect(x: center.x - coreR, y: center.y - coreR, width: coreR * 2, height: coreR * 2)
            ctx.fill(
                Path(ellipseIn: coreRect),
                with: .color(palette.isDark ? Color(panelHex: "080F17") : Color(panelHex: "1E293B"))
            )
            // Specular arc on top of core
            let specRect = CGRect(x: center.x - coreR * 0.85, y: center.y - coreR * 0.85, width: coreR * 1.7, height: coreR * 1.7)
            ctx.stroke(
                Path(ellipseIn: specRect),
                with: .color(Color.white.opacity(palette.isDark ? 0.35 : 0.45)),
                lineWidth: 0.8
            )
        }
    }
}
