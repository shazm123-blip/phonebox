import PhoneBoxKit
import SwiftUI

// MARK: - Main Thermal & Hardware Telemetry Page (`thermal`)

struct ThermalCard: View {
    @ObservedObject var feed: PanelFeed
    let model: PanelModel
    let options: Value

    @Environment(\.dinggaoStage) private var stage
    @Environment(\.panelReadingWidth) private var readingWidth
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    @State private var selectedWindow: ThermalWindow = .m10
    @State private var initializedDefaults = false
    @State private var scrubbedIndex: Int?
    @State private var appsExpandedOverride: Bool?
    @State private var showSensorSheet = false
    @State private var readOnlyHintVisible = false

    private enum LayoutKind {
        case compactPortrait
        case compactLandscape
        case regularPortrait
        case regularLandscape

        var isCompact: Bool {
            self == .compactPortrait || self == .compactLandscape
        }
        var isTwoColumn: Bool {
            self == .compactLandscape || self == .regularLandscape
        }
        var defaultAppsExpanded: Bool {
            self == .regularLandscape || self == .regularPortrait
        }
    }

    private func resolveLayout(for size: CGSize) -> LayoutKind {
        if readingWidth != nil {
            return .compactPortrait
        }
        let landscape = size.width > size.height
        if landscape && size.width >= 820 && size.height >= 500 {
            return .regularLandscape
        }
        if landscape && size.width >= 560 {
            return .compactLandscape
        }
        if size.width >= 600 {
            return .regularPortrait
        }
        return .compactPortrait
    }

    private var palette: ThermalGlassPalette {
        ThermalGlassPalette(
            isDark: stage.isDark,
            reduceTransparency: stage.reduceTransparency,
            increasedContrast: stage.increasedContrast
        )
    }

    private func applyDefaultsIfNeeded() {
        guard !initializedDefaults else { return }
        initializedDefaults = true
        if let w = ThermalWindow(rawValue: options["defaultWindow"].string) {
            selectedWindow = w
        }
    }

    var body: some View {
        GeometryReader { geo in
            let layout = resolveLayout(for: geo.size)
            let snapshot = ThermalTelemetryMath.parse(feed.value)
            let radius: CGFloat = layout == .compactLandscape ? 18 : 24
            let shape = RoundedRectangle(cornerRadius: radius, style: .continuous)

            ZStack {
                atmosphericBackdrop

                if let snap = snapshot {
                    hudShell(snapshot: snap, layout: layout, size: geo.size)
                } else {
                    loadingState
                }
            }
            .clipShape(shape)
            .overlay(
                shape.strokeBorder(
                    LinearGradient(
                        colors: [palette.borderTop, palette.borderEdge],
                        startPoint: .top,
                        endPoint: .bottom
                    ),
                    lineWidth: 1.0
                )
            )
            .onAppear { applyDefaultsIfNeeded() }
            .sheet(isPresented: $showSensorSheet) {
                if let snap = snapshot {
                    ThermalSensorDetailSheet(snapshot: snap, palette: palette)
                }
            }
        }
    }

    // MARK: - Atmospheric Backdrop & Frosted Glass Shell

    private var atmosphericBackdrop: some View {
        ZStack {
            LinearGradient(
                colors: [palette.backdropTop, palette.backdropMid, palette.backdropBottom],
                startPoint: .topLeading,
                endPoint: .bottomTrailing
            )
            if !palette.reduceTransparency {
                RadialGradient(
                    colors: [palette.backdropGlowA, .clear],
                    center: UnitPoint(x: 0.78, y: 0.62),
                    startRadius: 12,
                    endRadius: 340
                )
                RadialGradient(
                    colors: [palette.backdropGlowB, .clear],
                    center: UnitPoint(x: 0.16, y: 0.34),
                    startRadius: 10,
                    endRadius: 280
                )
                Rectangle()
                    .fill(palette.shellFill)
            } else {
                Rectangle()
                    .fill(palette.shellFill)
            }
        }
    }

    private var loadingState: some View {
        VStack(spacing: 12) {
            ProgressView()
                .tint(palette.inkPrimary)
            Text("正在读取 Mac 温控与硬件传感器…")
                .font(.callout.weight(.medium))
                .foregroundColor(palette.inkSecondary)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    @ViewBuilder
    private func hudShell(snapshot: ThermalSnapshot, layout: LayoutKind, size: CGSize) -> some View {
        switch layout {
        case .regularLandscape:
            // iPad Landscape: Balanced 2-Column Studio HUD with pinned header & footer
            let chartH = max(188, min(300, size.height - 445))
            VStack(spacing: 0) {
                headerBar(snapshot: snapshot, compact: false)
                    .padding(.horizontal, 22)
                    .padding(.top, 14)
                    .padding(.bottom, 10)

                hairlineDivider

                HStack(alignment: .top, spacing: 0) {
                    ScrollView(.vertical, showsIndicators: false) {
                        VStack(spacing: 16) {
                            fansSection(snapshot: snapshot, layout: layout, availableWidth: size.width * 0.48 - 44)
                            hairlineDivider
                            temperatureSection(snapshot: snapshot, layout: layout, chartHeight: chartH)
                        }
                        .padding(.horizontal, 22)
                        .padding(.vertical, 16)
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)

                    Rectangle()
                        .fill(palette.divider)
                        .frame(width: 1)

                    ScrollView(.vertical, showsIndicators: false) {
                        VStack(spacing: 18) {
                            telemetryGridSection(snapshot: snapshot, layout: layout)
                            hairlineDivider
                            topAppsSection(snapshot: snapshot, layout: layout, expandedLimit: 6)
                        }
                        .padding(.horizontal, 22)
                        .padding(.vertical, 16)
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                }

                hairlineDivider

                footerBar(snapshot: snapshot, compact: false)
                    .padding(.horizontal, 22)
                    .padding(.vertical, 10)
            }

        case .compactLandscape:
            // iPhone Landscape Desk Panel: Compact 2-Column HUD
            let chartH = max(72, min(116, size.height - 225))
            VStack(spacing: 0) {
                headerBar(snapshot: snapshot, compact: true)
                    .padding(.horizontal, 14)
                    .padding(.vertical, 7)

                hairlineDivider

                HStack(alignment: .top, spacing: 0) {
                    ScrollView(.vertical, showsIndicators: false) {
                        VStack(spacing: 9) {
                            fansSection(snapshot: snapshot, layout: layout, availableWidth: size.width * 0.49 - 24)
                            hairlineDivider
                            temperatureSection(snapshot: snapshot, layout: layout, chartHeight: chartH)
                        }
                        .padding(.horizontal, 12)
                        .padding(.vertical, 9)
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)

                    Rectangle()
                        .fill(palette.divider)
                        .frame(width: 1)

                    ScrollView(.vertical, showsIndicators: false) {
                        VStack(spacing: 10) {
                            telemetryGridSection(snapshot: snapshot, layout: layout)
                            hairlineDivider
                            topAppsSection(snapshot: snapshot, layout: layout, expandedLimit: 5)
                            hairlineDivider
                            footerBar(snapshot: snapshot, compact: true)
                        }
                        .padding(.horizontal, 12)
                        .padding(.vertical, 9)
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            }

        case .regularPortrait:
            // iPad Portrait: Pinned header & footer with spacious vertical balance
            let chartH = max(165, min(230, size.height * 0.19))
            VStack(spacing: 0) {
                headerBar(snapshot: snapshot, compact: false)
                    .padding(.horizontal, 22)
                    .padding(.top, 14)
                    .padding(.bottom, 10)

                hairlineDivider

                ScrollView(.vertical, showsIndicators: false) {
                    VStack(spacing: 16) {
                        fansSection(snapshot: snapshot, layout: layout, availableWidth: size.width - 44)
                        hairlineDivider
                        temperatureSection(snapshot: snapshot, layout: layout, chartHeight: chartH)
                        hairlineDivider
                        telemetryGridSection(snapshot: snapshot, layout: layout)
                        hairlineDivider
                        topAppsSection(snapshot: snapshot, layout: layout, expandedLimit: 6)
                    }
                    .padding(.horizontal, 22)
                    .padding(.vertical, 16)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)

                hairlineDivider

                footerBar(snapshot: snapshot, compact: false)
                    .padding(.horizontal, 22)
                    .padding(.vertical, 10)
            }

        case .compactPortrait:
            // iPhone Portrait: Faithful Fanito vertical stack tuned to fit cleanly
            let chartH = max(92, min(114, size.height * 0.145))
            ScrollView(.vertical, showsIndicators: false) {
                VStack(spacing: 11) {
                    headerBar(snapshot: snapshot, compact: true)
                    fansSection(snapshot: snapshot, layout: layout, availableWidth: size.width - 28)
                    hairlineDivider
                    temperatureSection(snapshot: snapshot, layout: layout, chartHeight: chartH)
                    hairlineDivider
                    telemetryGridSection(snapshot: snapshot, layout: layout)
                    hairlineDivider
                    topAppsSection(snapshot: snapshot, layout: layout, expandedLimit: 8)
                    hairlineDivider
                    footerBar(snapshot: snapshot, compact: true)
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 12)
            }
        }
    }

    private var hairlineDivider: some View {
        Rectangle()
            .fill(palette.divider)
            .frame(height: 1)
    }

    // MARK: - Band 1: Header Bar

    private func headerBar(snapshot: ThermalSnapshot, compact: Bool) -> some View {
        HStack(spacing: compact ? 8 : 10) {
            ZStack {
                RoundedRectangle(cornerRadius: 7, style: .continuous)
                    .fill(
                        LinearGradient(
                            colors: palette.isDark
                                ? [Color(panelHex: "38BDF8").opacity(0.32), Color(panelHex: "6366F1").opacity(0.34)]
                                : [Color(panelHex: "38BDF8").opacity(0.24), Color(panelHex: "3B82F6").opacity(0.24)],
                            startPoint: .topLeading,
                            endPoint: .bottomTrailing
                        )
                    )
                    .overlay(
                        RoundedRectangle(cornerRadius: 7, style: .continuous)
                            .strokeBorder(palette.borderTop, lineWidth: 0.75)
                    )
                Image(systemName: "fanblades.fill")
                    .font(.system(size: compact ? 11.5 : 13, weight: .semibold))
                    .foregroundColor(palette.inkPrimary)
            }
            .frame(width: compact ? 22 : 24, height: compact ? 22 : 24)
            .accessibilityHidden(true)

            Text("Thermal")
                .font(.system(size: compact ? 15 : 16, weight: .semibold, design: .rounded))
                .foregroundColor(palette.inkPrimary)

            if snapshot.host.readOnly {
                Text("只读")
                    .font(.system(size: 10, weight: .semibold))
                    .foregroundColor(palette.inkSecondary)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(Capsule(style: .continuous).fill(palette.insetFill))
                    .overlay(Capsule(style: .continuous).strokeBorder(palette.borderEdge, lineWidth: 0.6))
            }

            Spacer(minLength: 8)

            Button {
                showSensorSheet = true
            } label: {
                HStack(spacing: 4) {
                    Text(snapshot.host.chip)
                        .font(.system(size: compact ? 12 : 12.5, weight: .medium))
                        .foregroundColor(palette.inkSecondary)
                        .lineLimit(1)
                    Image(systemName: "chevron.right")
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundColor(palette.inkTertiary)
                }
                .padding(.vertical, 2)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("查看硬件与传感器详情")
        }
    }

    // MARK: - Band 2: Dual Fans + Proportional Read-Only Mode Bar

    private func fansSection(snapshot: ThermalSnapshot, layout: LayoutKind, availableWidth: CGFloat) -> some View {
        let narrow = availableWidth < 390
        return VStack(alignment: .leading, spacing: layout.isCompact ? 9 : 12) {
            if snapshot.fans.isEmpty {
                passiveCoolingBanner(snapshot: snapshot)
            } else if snapshot.fans.count == 1 {
                fanCell(fan: snapshot.fans[0], iconOnRight: false, layout: layout, narrow: narrow)
            } else {
                HStack(alignment: .top, spacing: narrow ? 12 : 18) {
                    fanCell(fan: snapshot.fans[0], iconOnRight: false, layout: layout, narrow: narrow)
                    fanCell(fan: snapshot.fans[1], iconOnRight: true, layout: layout, narrow: narrow)
                }
            }

            // 5-segment Fan Mode Strip — proportional widths so "Strong Cooling" NEVER truncates!
            HStack(spacing: 0) {
                ForEach(Array(ThermalFanModeSegment.allCases.enumerated()), id: \.element) { idx, seg in
                    if idx > 0 {
                        Spacer(minLength: narrow ? 1 : 4)
                    }
                    let active = snapshot.activeModeSegment == seg
                    Button {
                        withAnimation(reduceMotion ? nil : .easeInOut(duration: 0.18)) {
                            readOnlyHintVisible = true
                        }
                    } label: {
                        Text(seg.title)
                            .font(.system(size: narrow ? 10.5 : 12, weight: active ? .semibold : .medium))
                            .lineLimit(1)
                            .fixedSize(horizontal: true, vertical: false)
                            .foregroundColor(active ? palette.inkPrimary : palette.inkSecondary.opacity(0.78))
                            .padding(.vertical, narrow ? 6 : 7)
                            .padding(.horizontal, narrow ? 7 : 12)
                            .background(
                                RoundedRectangle(cornerRadius: 8, style: .continuous)
                                    .fill(active ? palette.pillActiveFill : .clear)
                            )
                            .overlay(
                                RoundedRectangle(cornerRadius: 8, style: .continuous)
                                    .strokeBorder(active ? palette.borderTop : .clear, lineWidth: 0.7)
                            )
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("\(seg.title)（只读状态）")
                    .accessibilityAddTraits(active ? .isSelected : [])
                }
            }
            .padding(3)
            .frame(maxWidth: .infinity)
            .background(
                RoundedRectangle(cornerRadius: 10, style: .continuous)
                    .fill(palette.insetFill)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 10, style: .continuous)
                    .strokeBorder(palette.borderEdge, lineWidth: 0.7)
            )

            // Status caption line
            HStack(spacing: 6) {
                Text(ThermalTelemetryMath.ruleCaption(for: snapshot))
                    .font(.system(size: layout.isCompact ? 11 : 12, weight: .medium))
                    .foregroundColor(palette.inkSecondary)
                    .lineLimit(2)
                Spacer(minLength: 0)
            }

            if readOnlyHintVisible {
                HStack(spacing: 8) {
                    Image(systemName: "lock.shield")
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundColor(palette.inkSecondary)
                    Text("当前为免权限只读监控模式，不写入 AppleSMC 风扇控制寄存器。")
                        .font(.system(size: 11))
                        .foregroundColor(palette.inkSecondary)
                    Spacer(minLength: 4)
                    Button {
                        withAnimation(reduceMotion ? nil : .easeOut(duration: 0.15)) {
                            readOnlyHintVisible = false
                        }
                    } label: {
                        Image(systemName: "xmark")
                            .font(.system(size: 10, weight: .bold))
                            .foregroundColor(palette.inkTertiary)
                            .padding(4)
                    }
                    .buttonStyle(.plain)
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 6)
                .background(
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .fill(palette.insetFill)
                )
            }
        }
    }

    private func passiveCoolingBanner(snapshot: ThermalSnapshot) -> some View {
        HStack(spacing: 12) {
            ThermalFanRotorIcon(rpm: 0, maxRpm: 5000, palette: palette, reduceMotion: true, size: 32)
            VStack(alignment: .leading, spacing: 2) {
                Text("无内置风扇（被动散热）")
                    .font(.system(size: 13.5, weight: .semibold))
                    .foregroundColor(palette.inkPrimary)
                Text("正在持续读取 \(snapshot.host.chip) 四路温度、功耗与核负载")
                    .font(.system(size: 11.5))
                    .foregroundColor(palette.inkSecondary)
            }
            Spacer(minLength: 0)
        }
        .padding(10)
        .background(RoundedRectangle(cornerRadius: 12, style: .continuous).fill(palette.insetFill))
    }

    private func fanCell(fan: ThermalFanInfo, iconOnRight: Bool, layout: LayoutKind, narrow: Bool) -> some View {
        let rotorSize: CGFloat = layout == .compactLandscape ? 26 : (narrow ? 30 : 36)
        let rpmFontSize: CGFloat = layout == .compactLandscape ? 20 : (narrow ? 23 : 29)
        let rangeFontSize: CGFloat = narrow ? 9.0 : 10.5

        return VStack(alignment: .leading, spacing: narrow ? 5 : 7) {
            HStack(alignment: .center, spacing: narrow ? 7 : 10) {
                if !iconOnRight {
                    ThermalFanRotorIcon(
                        rpm: fan.rpm, maxRpm: fan.maxRpm, palette: palette,
                        reduceMotion: reduceMotion, size: rotorSize
                    )
                }

                VStack(alignment: iconOnRight ? .trailing : .leading, spacing: 1) {
                    Text(fan.name)
                        .font(.system(size: narrow ? 11 : 12.5, weight: .medium))
                        .foregroundColor(palette.inkSecondary)
                        .lineLimit(1)
                    HStack(alignment: .firstTextBaseline, spacing: 3) {
                        Text(ThermalTelemetryMath.formatRpm(fan.rpm))
                            .font(.system(size: rpmFontSize, weight: .bold, design: .rounded).monospacedDigit())
                            .foregroundColor(palette.inkPrimary)
                            .lineLimit(1)
                            .minimumScaleFactor(0.8)
                        Text("rpm")
                            .font(.system(size: narrow ? 11 : 12.5, weight: .medium))
                            .foregroundColor(palette.inkTertiary)
                            .fixedSize(horizontal: true, vertical: false)
                    }
                }
                .frame(maxWidth: .infinity, alignment: iconOnRight ? .trailing : .leading)

                if iconOnRight {
                    ThermalFanRotorIcon(
                        rpm: fan.rpm, maxRpm: fan.maxRpm, palette: palette,
                        reduceMotion: reduceMotion, size: rotorSize
                    )
                }
            }

            ThermalFanSliderBar(
                actualFraction: fan.actualFraction,
                targetFraction: fan.targetFraction,
                palette: palette
            )

            // Uniform font size across Min / Target / Max (no per-label shrinking mismatch)
            HStack(spacing: 2) {
                Text("Min \(ThermalTelemetryMath.formatRpm(fan.minRpm))")
                    .fixedSize(horizontal: true, vertical: false)
                Spacer(minLength: 2)
                Text("Target \(ThermalTelemetryMath.formatRpm(fan.targetRpm))")
                    .fixedSize(horizontal: true, vertical: false)
                Spacer(minLength: 2)
                Text("Max \(ThermalTelemetryMath.formatRpm(fan.maxRpm))")
                    .fixedSize(horizontal: true, vertical: false)
            }
            .font(.system(size: rangeFontSize, weight: .medium).monospacedDigit())
            .foregroundColor(palette.inkTertiary)
            .lineLimit(1)
        }
        .frame(maxWidth: .infinity)
        .accessibilityElement(children: .combine)
        .accessibilityLabel("\(fan.name) 当前 \(ThermalTelemetryMath.formatRpm(fan.rpm)) 转每分，目标 \(ThermalTelemetryMath.formatRpm(fan.targetRpm))")
    }

    // MARK: - Band 3: Temperature + Fans Synchronized Chart

    private func temperatureSection(snapshot: ThermalSnapshot, layout: LayoutKind, chartHeight: CGFloat) -> some View {
        let series = snapshot.series(for: selectedWindow)
        let peak = snapshot.peakTemp(for: selectedWindow)
        let statusTint = palette.statusTint(snapshot.temps.status)
        let compact = layout.isCompact

        return VStack(alignment: .leading, spacing: compact ? 7 : 9) {
            // Header row + single-line non-wrapping 10m / 30m / 1h switcher
            HStack(alignment: .center, spacing: compact ? 6 : 8) {
                HStack(alignment: .firstTextBaseline, spacing: compact ? 6 : 8) {
                    Text("Temperature")
                        .font(.system(size: compact ? 13.5 : 15, weight: .semibold))
                        .foregroundColor(palette.inkPrimary)
                        .lineLimit(1)

                    HStack(spacing: 3) {
                        Text("Peak")
                            .foregroundColor(palette.inkTertiary)
                        Text(ThermalTelemetryMath.formatTempC(peak))
                            .fontWeight(.semibold)
                            .foregroundColor(palette.inkPrimary)
                    }
                    .font(.system(size: compact ? 11 : 12.5).monospacedDigit())
                    .lineLimit(1)

                    HStack(spacing: 3) {
                        Circle()
                            .fill(statusTint)
                            .frame(width: 5.5, height: 5.5)
                        Text(snapshot.temps.status.title)
                            .font(.system(size: compact ? 11 : 12.5, weight: .medium))
                            .foregroundColor(statusTint)
                            .lineLimit(1)
                    }
                }
                .minimumScaleFactor(0.82)

                Spacer(minLength: 4)

                // 10m / 30m / 1h segmented selector — strictly single-line fixed width!
                HStack(spacing: 2) {
                    ForEach(ThermalWindow.allCases, id: \.self) { w in
                        let active = selectedWindow == w
                        Button {
                            withAnimation(reduceMotion ? nil : .easeInOut(duration: 0.16)) {
                                selectedWindow = w
                                scrubbedIndex = nil
                            }
                        } label: {
                            Text(w.label)
                                .font(.system(size: compact ? 10.5 : 11.5, weight: active ? .semibold : .medium).monospacedDigit())
                                .lineLimit(1)
                                .fixedSize(horizontal: true, vertical: false)
                                .foregroundColor(active ? palette.inkPrimary : palette.inkSecondary)
                                .padding(.horizontal, compact ? 6 : 9)
                                .padding(.vertical, compact ? 4 : 5)
                                .background(
                                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                                        .fill(active ? palette.pillActiveFill : .clear)
                                )
                        }
                        .buttonStyle(.plain)
                        .accessibilityAddTraits(active ? .isSelected : [])
                    }
                }
                .padding(2)
                .background(
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .fill(palette.insetFill)
                )
                .fixedSize(horizontal: true, vertical: false)
            }

            // 4-channel Legend with matching stroke styles
            HStack(spacing: compact ? 10 : 14) {
                legendItem(label: "CPU", temp: snapshot.temps.cpu, style: .solidBold, compact: compact)
                legendItem(label: "GPU", temp: snapshot.temps.gpu, style: .solidThin, compact: compact)
                legendItem(label: "SSD", temp: snapshot.temps.ssd, style: .dashed, compact: compact)
                legendItem(label: "Battery", temp: snapshot.temps.battery, style: .dotted, compact: compact)
                Spacer(minLength: 0)
            }

            ThermalTimelineChartView(
                points: series,
                palette: palette,
                chartHeight: chartHeight,
                scrubbedIndex: $scrubbedIndex
            )
        }
    }

    private enum LegendStrokeStyle {
        case solidBold, solidThin, dashed, dotted
    }

    private func legendItem(label: String, temp: Double?, style: LegendStrokeStyle, compact: Bool) -> some View {
        HStack(spacing: 4) {
            Canvas { ctx, sz in
                let y = sz.height / 2
                var path = Path()
                path.move(to: CGPoint(x: 0, y: y))
                path.addLine(to: CGPoint(x: sz.width, y: y))
                switch style {
                case .solidBold:
                    ctx.stroke(path, with: .color(palette.chartCpuStroke), style: StrokeStyle(lineWidth: 2.2, lineCap: .round))
                case .solidThin:
                    ctx.stroke(path, with: .color(palette.chartGpuStroke), style: StrokeStyle(lineWidth: 1.3, lineCap: .round))
                case .dashed:
                    ctx.stroke(path, with: .color(palette.chartSsdStroke), style: StrokeStyle(lineWidth: 1.3, lineCap: .round, dash: [4, 2.5]))
                case .dotted:
                    ctx.stroke(path, with: .color(palette.chartBatStroke), style: StrokeStyle(lineWidth: 1.4, lineCap: .round, dash: [1.3, 2.3]))
                }
            }
            .frame(width: compact ? 11 : 14, height: 10)

            Text(label)
                .font(.system(size: compact ? 11 : 12, weight: .medium))
                .foregroundColor(palette.inkSecondary)
                .lineLimit(1)

            Text(ThermalTelemetryMath.formatTempShort(temp))
                .font(.system(size: compact ? 11 : 12, weight: .bold).monospacedDigit())
                .foregroundColor(palette.inkPrimary)
                .lineLimit(1)
        }
        .fixedSize(horizontal: true, vertical: false)
    }

    // MARK: - Band 4: 2×3 Hardware Telemetry Grid

    private func telemetryGridSection(snapshot: ThermalSnapshot, layout: LayoutKind) -> some View {
        let rowSpacing: CGFloat
        let colSpacing: CGFloat
        let microHeight: CGFloat
        switch layout {
        case .compactLandscape:
            rowSpacing = 10; colSpacing = 12; microHeight = 24
        case .compactPortrait:
            rowSpacing = 11; colSpacing = 14; microHeight = 30
        case .regularPortrait:
            rowSpacing = 16; colSpacing = 22; microHeight = 46
        case .regularLandscape:
            rowSpacing = 18; colSpacing = 22; microHeight = 52
        }
        let ultraCompact = layout.isCompact

        return VStack(spacing: rowSpacing) {
            HStack(alignment: .top, spacing: colSpacing) {
                cpuTile(cpu: snapshot.cpu, chartHeight: microHeight, compact: ultraCompact)
                memoryTile(memory: snapshot.memory, chartHeight: microHeight, compact: ultraCompact)
            }
            HStack(alignment: .top, spacing: colSpacing) {
                networkTile(network: snapshot.network, chartHeight: microHeight, compact: ultraCompact)
                gpuTile(gpu: snapshot.gpu, chartHeight: microHeight, compact: ultraCompact)
            }
            HStack(alignment: .top, spacing: colSpacing) {
                storageTile(storage: snapshot.storage, chartHeight: microHeight, compact: ultraCompact)
                powerTile(power: snapshot.power, chartHeight: microHeight, compact: ultraCompact)
            }
        }
    }

    private func cpuTile(cpu: ThermalCpuInfo, chartHeight: CGFloat, compact: Bool) -> some View {
        VStack(alignment: .leading, spacing: compact ? 6 : 8) {
            HStack(spacing: 4) {
                Image(systemName: "cpu")
                    .font(.system(size: compact ? 11 : 12, weight: .medium))
                    .foregroundColor(palette.inkTertiary)
                Text("CPU")
                    .font(.system(size: compact ? 11.5 : 12.5, weight: .medium))
                    .foregroundColor(palette.inkSecondary)
                    .lineLimit(1)
                Spacer(minLength: 2)
                HStack(spacing: 3) {
                    Text("\(Int(cpu.pct.rounded()))%")
                        .fontWeight(.bold)
                        .foregroundColor(palette.inkPrimary)
                    if let ghz = ThermalTelemetryMath.formatGhz(cpu.freqGhz) {
                        Text("·")
                            .foregroundColor(palette.inkTertiary)
                        Text(ghz)
                            .fontWeight(.semibold)
                            .foregroundColor(palette.inkPrimary)
                    }
                }
                .font(.system(size: compact ? 11 : 12.5).monospacedDigit())
                .lineLimit(1)
                .fixedSize(horizontal: true, vertical: false)
            }

            ThermalCpuCoresChart(cores: cpu.cores, palette: palette)
                .frame(height: chartHeight)
        }
        .frame(maxWidth: .infinity)
        .accessibilityElement(children: .combine)
        .accessibilityLabel("处理器使用率 \(Int(cpu.pct.rounded()))%，\(ThermalTelemetryMath.formatGhz(cpu.freqGhz) ?? "")")
    }

    private func memoryTile(memory: ThermalMemoryInfo, chartHeight: CGFloat, compact: Bool) -> some View {
        VStack(alignment: .leading, spacing: compact ? 6 : 8) {
            HStack(spacing: 4) {
                Image(systemName: "memorychip")
                    .font(.system(size: compact ? 11 : 12, weight: .medium))
                    .foregroundColor(palette.inkTertiary)
                Spacer(minLength: 4)
                Text(ThermalTelemetryMath.formatCompactMemory(usedGb: memory.usedGb, totalGb: memory.totalGb))
                    .font(.system(size: compact ? 11 : 12.5, weight: .semibold).monospacedDigit())
                    .foregroundColor(palette.inkPrimary)
                    .lineLimit(1)
                    .fixedSize(horizontal: true, vertical: false)
            }

            ThermalMemoryMatrixChart(memory: memory, palette: palette)
                .frame(height: chartHeight)
        }
        .frame(maxWidth: .infinity)
        .accessibilityElement(children: .combine)
        .accessibilityLabel("内存 \(ThermalTelemetryMath.formatCompactMemory(usedGb: memory.usedGb, totalGb: memory.totalGb))")
    }

    private func networkTile(network: ThermalNetworkInfo, chartHeight: CGFloat, compact: Bool) -> some View {
        VStack(alignment: .leading, spacing: compact ? 6 : 8) {
            HStack(spacing: 3) {
                Image(systemName: "arrow.up.arrow.down")
                    .font(.system(size: compact ? 10 : 11, weight: .semibold))
                    .foregroundColor(palette.inkTertiary)
                Text("Network")
                    .font(.system(size: compact ? 11 : 12.5, weight: .medium))
                    .foregroundColor(palette.inkSecondary)
                    .lineLimit(1)
                    .minimumScaleFactor(0.85)
                Spacer(minLength: 2)
                HStack(spacing: compact ? 4 : 6) {
                    Text("↓\(ThermalTelemetryMath.formatCompactBytesRate(network.downBps, ultraCompact: compact))")
                    Text("↑\(ThermalTelemetryMath.formatCompactBytesRate(network.upBps, ultraCompact: compact))")
                }
                .font(.system(size: compact ? 10.5 : 12, weight: .semibold).monospacedDigit())
                .foregroundColor(palette.inkPrimary)
                .lineLimit(1)
                .fixedSize(horizontal: true, vertical: false)
            }

            ThermalNetworkDotsChart(
                historyDown: network.historyDown,
                historyUp: network.historyUp,
                palette: palette
            )
            .frame(height: chartHeight)
        }
        .frame(maxWidth: .infinity)
        .accessibilityElement(children: .combine)
        .accessibilityLabel("网络下载 \(ThermalTelemetryMath.formatCompactBytesRate(network.downBps))，上传 \(ThermalTelemetryMath.formatCompactBytesRate(network.upBps))")
    }

    private func gpuTile(gpu: ThermalGpuInfo, chartHeight: CGFloat, compact: Bool) -> some View {
        VStack(alignment: .leading, spacing: compact ? 6 : 8) {
            HStack(spacing: 4) {
                Image(systemName: "display")
                    .font(.system(size: compact ? 11 : 12, weight: .medium))
                    .foregroundColor(palette.inkTertiary)
                Text("GPU")
                    .font(.system(size: compact ? 11.5 : 12.5, weight: .medium))
                    .foregroundColor(palette.inkSecondary)
                Spacer(minLength: 4)
                Text("\(Int(gpu.pct.rounded()))%")
                    .font(.system(size: compact ? 11.5 : 13, weight: .bold).monospacedDigit())
                    .foregroundColor(palette.inkPrimary)
            }

            ThermalGpuSparklineChart(history: gpu.history, palette: palette)
                .frame(height: chartHeight)
        }
        .frame(maxWidth: .infinity)
        .accessibilityElement(children: .combine)
        .accessibilityLabel("显卡占用 \(Int(gpu.pct.rounded()))%")
    }

    private func storageTile(storage: ThermalStorageInfo, chartHeight: CGFloat, compact: Bool) -> some View {
        VStack(alignment: .leading, spacing: compact ? 6 : 8) {
            HStack(spacing: 4) {
                Image(systemName: "internaldrive")
                    .font(.system(size: compact ? 11 : 12, weight: .medium))
                    .foregroundColor(palette.inkTertiary)
                Text("Storage")
                    .font(.system(size: compact ? 11 : 12.5, weight: .medium))
                    .foregroundColor(palette.inkSecondary)
                    .lineLimit(1)
                Spacer(minLength: 2)
                Text(ThermalTelemetryMath.formatStoragePair(usedGb: storage.usedGb, totalGb: storage.totalGb))
                    .font(.system(size: compact ? 10.5 : 12, weight: .semibold).monospacedDigit())
                    .foregroundColor(palette.inkPrimary)
                    .lineLimit(1)
                    .fixedSize(horizontal: true, vertical: false)
            }

            ThermalStorageWaveChart(
                historyRead: storage.historyRead,
                historyWrite: storage.historyWrite,
                palette: palette
            )
            .frame(height: chartHeight)
        }
        .frame(maxWidth: .infinity)
        .accessibilityElement(children: .combine)
        .accessibilityLabel("存储 \(ThermalTelemetryMath.formatStoragePair(usedGb: storage.usedGb, totalGb: storage.totalGb))")
    }

    private func powerTile(power: ThermalPowerInfo, chartHeight: CGFloat, compact: Bool) -> some View {
        VStack(alignment: .leading, spacing: compact ? 4 : 6) {
            HStack(spacing: 4) {
                Image(systemName: power.hasBattery ? "battery.75" : "bolt.fill")
                    .font(.system(size: compact ? 11 : 12, weight: .medium))
                    .foregroundColor(palette.inkTertiary)
                Text("Power")
                    .font(.system(size: compact ? 11.5 : 12.5, weight: .medium))
                    .foregroundColor(palette.inkSecondary)
                Spacer(minLength: 4)
                if let pct = power.batteryPct {
                    HStack(spacing: 2) {
                        if power.externalConnected {
                            Image(systemName: "bolt.fill")
                                .font(.system(size: 9.5, weight: .bold))
                                .foregroundColor(palette.inkSecondary)
                        }
                        Text("\(Int(pct.rounded()))%")
                            .font(.system(size: compact ? 11.5 : 13, weight: .bold).monospacedDigit())
                            .foregroundColor(palette.inkPrimary)
                    }
                } else {
                    Text("AC")
                        .font(.system(size: compact ? 11.5 : 12.5, weight: .bold))
                        .foregroundColor(palette.inkPrimary)
                }
            }

            ThermalPowerFlowView(power: power, palette: palette, reduceMotion: reduceMotion)
                .frame(minHeight: chartHeight + 4)
        }
        .frame(maxWidth: .infinity)
        .accessibilityElement(children: .combine)
        .accessibilityLabel("功耗 适配器 \(ThermalTelemetryMath.formatWatts(power.adapterWatts))，系统 \(ThermalTelemetryMath.formatWatts(power.systemWatts))")
    }

    // MARK: - Band 5: Top CPU Apps

    private func topAppsSection(snapshot: ThermalSnapshot, layout: LayoutKind, expandedLimit: Int) -> some View {
        let top = snapshot.topApps
        let expanded = appsExpandedOverride ?? layout.defaultAppsExpanded
        let shades: [Color] = [
            palette.inkPrimary.opacity(0.92),
            palette.inkPrimary.opacity(0.62),
            palette.inkPrimary.opacity(0.40),
            palette.inkPrimary.opacity(0.26),
            palette.inkPrimary.opacity(0.18),
        ]
        let fractions = ThermalTelemetryMath.appShareFractions(apps: top.apps, totalCpuPct: top.totalCpuPct, maxCount: 5)

        return VStack(alignment: .leading, spacing: layout.isCompact ? 8 : 10) {
            Button {
                withAnimation(reduceMotion ? nil : .easeInOut(duration: 0.2)) {
                    appsExpandedOverride = !expanded
                }
            } label: {
                HStack(spacing: 8) {
                    Text("Top CPU Apps")
                        .font(.system(size: layout.isCompact ? 13.5 : 14.5, weight: .semibold))
                        .foregroundColor(palette.inkPrimary)
                    Spacer(minLength: 4)
                    Text("\(top.appCount) apps")
                        .font(.system(size: layout.isCompact ? 11.5 : 12.5, weight: .medium).monospacedDigit())
                        .foregroundColor(palette.inkTertiary)
                    Text("\(Int(top.totalCpuPct.rounded()))%")
                        .font(.system(size: layout.isCompact ? 12.5 : 13.5, weight: .bold).monospacedDigit())
                        .foregroundColor(palette.inkPrimary)
                    Image(systemName: expanded ? "chevron.up" : "chevron.down")
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundColor(palette.inkTertiary)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)

            // Stacked segmented horizontal share bar
            GeometryReader { geo in
                let totalW = max(1, geo.size.width)
                ZStack(alignment: .leading) {
                    RoundedRectangle(cornerRadius: 4, style: .continuous)
                        .fill(palette.trackFillMuted)
                    HStack(spacing: 2) {
                        ForEach(Array(fractions.enumerated()), id: \.offset) { idx, frac in
                            let segW = max(frac > 0.004 ? 6 : 0, CGFloat(frac) * totalW)
                            if segW > 0 {
                                RoundedRectangle(cornerRadius: 3, style: .continuous)
                                    .fill(shades[idx % shades.count])
                                    .frame(width: segW)
                            }
                        }
                    }
                }
            }
            .frame(height: 8)

            // Inline top 3 chips (when collapsed) or clean multi-row table (when expanded)
            if !expanded {
                HStack(spacing: 10) {
                    ForEach(Array(top.apps.prefix(3).enumerated()), id: \.element.id) { idx, app in
                        HStack(spacing: 4) {
                            RoundedRectangle(cornerRadius: 2, style: .continuous)
                                .fill(shades[idx % shades.count])
                                .frame(width: 7, height: 7)
                            Text(app.displayName)
                                .font(.system(size: 11, weight: .medium))
                                .foregroundColor(palette.inkSecondary)
                                .lineLimit(1)
                            Text("\(Int(app.cpu.rounded()))%")
                                .font(.system(size: 11, weight: .bold).monospacedDigit())
                                .foregroundColor(palette.inkPrimary)
                                .fixedSize(horizontal: true, vertical: false)
                        }
                    }
                    Spacer(minLength: 0)
                }
            } else if !top.apps.isEmpty {
                VStack(spacing: layout.isCompact ? 5 : 7) {
                    ForEach(Array(top.apps.prefix(expandedLimit).enumerated()), id: \.element.id) { idx, app in
                        HStack(spacing: 8) {
                            RoundedRectangle(cornerRadius: 2, style: .continuous)
                                .fill(shades[min(idx, shades.count - 1)])
                                .frame(width: 7, height: 7)
                            Text(app.displayName)
                                .font(.system(size: layout.isCompact ? 11.5 : 12.5, weight: .medium))
                                .foregroundColor(palette.inkPrimary)
                                .lineLimit(1)
                            if app.count > 1 {
                                Text("×\(app.count)")
                                    .font(.system(size: 10.5, weight: .medium).monospacedDigit())
                                    .foregroundColor(palette.inkTertiary)
                            }
                            Spacer(minLength: 4)
                            Text(formatAppMem(app.memMb))
                                .font(.system(size: layout.isCompact ? 10.5 : 11.5, weight: .medium).monospacedDigit())
                                .foregroundColor(palette.inkTertiary)
                            Text(String(format: "%.1f%%", app.cpu))
                                .font(.system(size: layout.isCompact ? 11.5 : 12.5, weight: .semibold).monospacedDigit())
                                .foregroundColor(palette.inkPrimary)
                                .frame(width: 44, alignment: .trailing)
                        }
                        .padding(.vertical, 2)
                    }
                }
                .padding(.top, 2)
            }
        }
    }

    private func formatAppMem(_ mb: Double) -> String {
        if mb >= 1024 {
            return String(format: "%.1f GB", mb / 1024.0)
        }
        return String(format: "%.0f MB", mb)
    }

    // MARK: - Band 6: Live Uptime Footer + Action Buttons

    private func footerBar(snapshot: ThermalSnapshot, compact: Bool) -> some View {
        HStack(spacing: 8) {
            TimelineView(.periodic(from: .now, by: 1)) { clock in
                let drift = max(0, Int64(clock.date.timeIntervalSince(feed.receivedAt)))
                let up = ThermalTelemetryMath.uptimeParts(snapshot.uptimeSec + drift)
                uptimeLabel(parts: up, compact: compact)
            }

            Spacer(minLength: 6)

            Button {
                showSensorSheet = true
            } label: {
                Image(systemName: "gearshape")
                    .font(.system(size: compact ? 12.5 : 14, weight: .medium))
                    .foregroundColor(palette.inkSecondary)
                    .frame(width: compact ? 30 : 34, height: compact ? 30 : 34)
                    .background(Circle().fill(palette.insetFill))
                    .overlay(Circle().strokeBorder(palette.borderEdge, lineWidth: 0.7))
            }
            .buttonStyle(.plain)
            .frame(minWidth: 34, minHeight: 34)
            .accessibilityLabel("传感器与硬件详情")

            Button {
                model.refresh()
            } label: {
                Image(systemName: "arrow.clockwise")
                    .font(.system(size: compact ? 12.5 : 14, weight: .medium))
                    .foregroundColor(palette.inkSecondary)
                    .frame(width: compact ? 30 : 34, height: compact ? 30 : 34)
                    .background(Circle().fill(palette.insetFill))
                    .overlay(Circle().strokeBorder(palette.borderEdge, lineWidth: 0.7))
            }
            .buttonStyle(.plain)
            .frame(minWidth: 34, minHeight: 34)
            .accessibilityLabel("刷新温控遥测")
        }
    }

    private func uptimeLabel(parts: ThermalUptimeParts, compact: Bool) -> some View {
        HStack(spacing: 3) {
            Text("Up").foregroundColor(palette.inkTertiary)
            if parts.days > 0 {
                Text("\(parts.days)").fontWeight(.bold).foregroundColor(palette.inkPrimary)
                Text("d").foregroundColor(palette.inkTertiary)
            }
            Text("\(parts.hours)").fontWeight(.bold).foregroundColor(palette.inkPrimary)
            Text("h").foregroundColor(palette.inkTertiary)
            Text("\(parts.minutes)").fontWeight(.bold).foregroundColor(palette.inkPrimary)
            Text("min").foregroundColor(palette.inkTertiary)
            Text("\(parts.seconds)").fontWeight(.bold).foregroundColor(palette.inkPrimary)
            Text("s").foregroundColor(palette.inkTertiary)
        }
        .font(.system(size: compact ? 11.5 : 12.5).monospacedDigit())
        .lineLimit(1)
    }
}

// MARK: - Sensor & Hardware Detail Sheet

private struct ThermalSensorDetailSheet: View {
    let snapshot: ThermalSnapshot
    let palette: ThermalGlassPalette
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationView {
            List {
                Section("设备与采集模式") {
                    detailRow("芯片", snapshot.host.chip)
                    detailRow("机型标识", snapshot.host.model)
                    detailRow("风扇控制模式", snapshot.host.readOnly ? "免权限只读监控" : snapshot.fanMode)
                    if let maxGhz = ThermalTelemetryMath.formatGhz(snapshot.cpu.maxFreqGhz) {
                        detailRow("性能核最高睿频", maxGhz)
                    }
                    detailRow("核心拓扑", "\(snapshot.cpu.pCoreCount)P + \(snapshot.cpu.eCoreCount)E")
                }

                if !snapshot.fans.isEmpty {
                    Section("风扇传感器 (AppleSMC)") {
                        ForEach(snapshot.fans) { fan in
                            VStack(alignment: .leading, spacing: 4) {
                                HStack {
                                    Text(fan.name).font(.body.weight(.semibold))
                                    Spacer()
                                    Text("\(ThermalTelemetryMath.formatRpm(fan.rpm)) rpm")
                                        .font(.body.monospacedDigit())
                                }
                                Text(
                                    "Min \(ThermalTelemetryMath.formatRpm(fan.minRpm)) · Target \(ThermalTelemetryMath.formatRpm(fan.targetRpm)) · Max \(ThermalTelemetryMath.formatRpm(fan.maxRpm)) · \(fan.mode.uppercased())"
                                )
                                .font(.caption.monospacedDigit())
                                .foregroundColor(.secondary)
                            }
                            .padding(.vertical, 2)
                        }
                    }
                }

                Section("四路温度") {
                    detailRow("CPU 封装温度", ThermalTelemetryMath.formatTempC(snapshot.temps.cpu))
                    detailRow("GPU 芯片温度", ThermalTelemetryMath.formatTempC(snapshot.temps.gpu))
                    detailRow("SSD / NAND 温度", ThermalTelemetryMath.formatTempC(snapshot.temps.ssd))
                    detailRow("电池温度", ThermalTelemetryMath.formatTempC(snapshot.temps.battery))
                }

                Section("内存构成") {
                    detailRow("已用 / 总计", ThermalTelemetryMath.formatCompactMemory(usedGb: snapshot.memory.usedGb, totalGb: snapshot.memory.totalGb))
                    detailRow("活跃应用", String(format: "%.1f GB", snapshot.memory.activeGb))
                    detailRow("联动内存 (Wired)", String(format: "%.1f GB", snapshot.memory.wiredGb))
                    detailRow("已压缩", String(format: "%.1f GB", snapshot.memory.compressedGb))
                    detailRow("文件缓存", String(format: "%.1f GB", snapshot.memory.cachedGb))
                    detailRow("空闲可用", String(format: "%.1f GB", snapshot.memory.freeGb))
                }

                Section("电源遥测") {
                    if let pct = snapshot.power.batteryPct {
                        detailRow("电池电量", "\(Int(pct.rounded()))%")
                    }
                    detailRow("适配器输入", ThermalTelemetryMath.formatWatts(snapshot.power.adapterWatts))
                    detailRow("整机功耗", ThermalTelemetryMath.formatWatts(snapshot.power.systemWatts))
                    detailRow("电池净功率", ThermalTelemetryMath.formatWatts(snapshot.power.batteryWatts))
                    if let rated = snapshot.power.adapterRatedWatts {
                        detailRow("电源适配器规格", ThermalTelemetryMath.formatWatts(rated))
                    }
                }
            }
            .navigationTitle("温控与硬件详情")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("完成") { dismiss() }
                }
            }
        }
        .navigationViewStyle(.stack)
    }

    private func detailRow(_ title: String, _ value: String) -> some View {
        HStack {
            Text(title)
            Spacer()
            Text(value)
                .foregroundColor(.secondary)
                .monospacedDigit()
        }
    }
}
