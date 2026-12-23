import PhoneBoxKit
import SwiftUI

// MARK: - Main AI Usage Page Card (`ai-usage`)

struct AIUsageCard: View {
    let feed: PanelFeed
    let work: PanelFeed
    let quotas: PanelFeed
    let model: PanelModel
    let options: Value

    @Environment(\.dinggaoStage) private var stage
    @Environment(\.panelReadingWidth) private var readingWidth

    @AppStorage("aiUsage.showClaudeQuota") private var showClaudeQuota = false
    @State private var selectedOrigin: DinggaoUsageOriginFilter = .all
    @State private var selectedRange: DinggaoUsageRange = .days30
    @State private var breakdownMode: DinggaoUsageBreakdownMode = .tools
    @State private var expansion = UsageExpansion()
    @State private var initializedDefaults = false
    @State private var activeSheet: ActiveSheet?
    @State private var snapshot: Snapshot?

    // Keep labels and values together while a new selection is computed.
    private var originFilter: DinggaoUsageOriginFilter { snapshot?.key.origin ?? selectedOrigin }
    private var timeRange: DinggaoUsageRange { snapshot?.key.range ?? selectedRange }

    private enum ActiveSheet: Identifiable {
        case rowDetail(DinggaoUsageBreakdownRow, DinggaoUsageRange, DinggaoUsageBreakdownMode)
        case fullBreakdown(AIUsageBreakdownSnapshot)
        case sources([DinggaoUsageSourceInfo], Double?)

        var id: String {
            switch self {
            case .rowDetail(let row, _, let mode):
                return "row::\(mode.rawValue)::\(row.id)"
            case .fullBreakdown:
                return "fullBreakdown"
            case .sources:
                return "sources"
            }
        }
    }

    private struct Selection: Equatable {
        let origin: DinggaoUsageOriginFilter
        let range: DinggaoUsageRange
        let weeks: Int
    }

    private struct Snapshot {
        let key: Selection
        let summary: DinggaoUsageSummary
    }

    // Observing the three feeds here avoids rebuilding the dashboard first with
    // the old summary and again when the worker finishes.
    private struct Refresh: View {
        @ObservedObject var feed: PanelFeed
        @ObservedObject var work: PanelFeed
        @ObservedObject var quotas: PanelFeed
        let selection: Selection
        @Binding var snapshot: Snapshot?
        @State private var worker = UsageSummaryWorker()

        private struct Revision: Equatable {
            let usage, work, quotas: Date
            let selection: Selection
        }

        var body: some View {
            let revision = Revision(usage: feed.receivedAt, work: work.receivedAt,
                                    quotas: quotas.receivedAt, selection: selection)
            Color.clear.task(id: revision) {
                guard feed.value != .null else { snapshot = nil; return }
                let previous = snapshot?.key == selection ? snapshot?.summary : nil
                let result = await worker.summary(usage: feed.value, work: work.value, quotas: quotas.value,
                                                  origin: selection.origin, range: selection.range,
                                                  heatmapWeeks: selection.weeks, replacing: previous)
                guard !Task.isCancelled, let result else { return }
                // Defer polling updates while UIKit is tracking a finger on a scroll view.
                if previous != nil {
                    await withCheckedContinuation { continuation in
                        RunLoop.main.perform(inModes: [.default]) { continuation.resume() }
                    }
                    guard !Task.isCancelled else { return }
                }
                snapshot = Snapshot(key: selection, summary: result)
            }
        }
    }

    private func openFullBreakdown(currentSummary: DinggaoUsageSummary) {
        activeSheet = .fullBreakdown(
            AIUsageBreakdownSnapshot(
                origin: originFilter,
                range: timeRange,
                initialMode: breakdownMode,
                toolsSummary: currentSummary.displaying(.tools),
                modelsSummary: currentSummary.displaying(.models)
            )
        )
    }

    private func applyDefaultsIfNeeded() {
        guard !initializedDefaults else { return }
        initializedDefaults = true
        if let r = DinggaoUsageRange(rawValue: options["defaultRange"].string) {
            selectedRange = r
        }
        if let o = DinggaoUsageOriginFilter(rawValue: options["defaultOrigin"].string) {
            selectedOrigin = o
        }
    }

    var body: some View {
        Group {
            if readingWidth != nil {
                withSummary(weeks: 26) { readingLayout(summary: $0) }
            } else {
                dashboard
            }
        }
        .onAppear { applyDefaultsIfNeeded() }
        .sheet(item: $activeSheet) { sheet in
            sheetContent(sheet)
        }
    }

    private func withSummary<Content: View>(weeks: Int, @ViewBuilder content: (DinggaoUsageSummary) -> Content) -> some View {
        Group {
            if let snapshot {
                content(snapshot.summary.displaying(breakdownMode))
            } else {
                loadingState
            }
        }
        .background {
            Refresh(feed: feed, work: work, quotas: quotas,
                    selection: Selection(origin: selectedOrigin, range: selectedRange, weeks: weeks),
                    snapshot: $snapshot)
                .allowsHitTesting(false)
        }
    }

    private var dashboard: some View {
        GeometryReader { geo in
            let landscape = geo.size.width >= 820 && geo.size.width > geo.size.height
            withSummary(weeks: landscape ? 26 : 31) { summary in
                if landscape {
                    if geo.size.height < 650 {
                        ScrollView { landscapeLayout(summary: summary, size: CGSize(width: geo.size.width, height: 704)).frame(height: 704) }
                    } else {
                        landscapeLayout(summary: summary, size: geo.size)
                    }
                } else {
                    ScrollView {
                        portraitLayout(summary: summary, size: geo.size)
                    }
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        }
    }

    @ViewBuilder private func sheetContent(_ sheet: ActiveSheet) -> some View {
        switch sheet {
        case .rowDetail(let row, let range, let mode):
            AIUsageDetailSheet(row: row, range: range, mode: mode)
                .environment(\.dinggaoStage, stage)
        case .fullBreakdown(let snapshot):
            AIUsageBreakdownSheet(snapshot: snapshot)
                .environment(\.dinggaoStage, stage)
        case .sources(let sources, let updatedAtMs):
            AIUsageSourcesSheet(sources: sources, updatedAtMs: updatedAtMs, timings: expansion.timings)
                .environment(\.dinggaoStage, stage)
        }
    }

    private var loadingState: some View {
        VStack(spacing: 10) {
            ProgressView()
                .tint(stage.focalAccent)
            Text("正在扫描 Mac 本地 AI 用量日志…")
                .font(.callout.weight(.medium))
                .foregroundColor(stage.inkSecondary)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    // MARK: - Landscape Layout (iPad mini 4 1024×768 primary desk stage)

    private func landscapeLayout(summary: DinggaoUsageSummary, size: CGSize) -> some View {
        let layout = UsageDashboardLayout(height: size.height, expanded: false)
        let gap = layout.gap
        let kpiHeight = layout.kpiHeight

        return VStack(spacing: gap) {
            headerBar(summary: summary, compact: false)

            landscapeMetrics(summary)
                .frame(height: kpiHeight)
            usageWindows(summary, compact: false)
                .fixedSize(horizontal: false, vertical: true)
                .frame(minHeight: layout.telemetryHeight)

            UsageLandscapeDetail(
                size: size, expansion: expansion,
                bars: UsageInspector(reset: timeRange, origin: originFilter) { dashboardBars(summary, selection: $0) },
                heatmap: UsageInspector(reset: timeRange, origin: originFilter) {
                    heatmapCard(summary: summary, weeks: 26, compact: true, selection: $0)
                },
                breakdown: dashboardBreakdown(summary),
                table: UsageRequestTable(requests: summary.requestList, expansion: expansion, origin: originFilter)
            )
        }
    }

    // MARK: - Portrait Layout (iPad mini 4 768×1024 adaptive stage)

    private func portraitLayout(summary: DinggaoUsageSummary, size: CGSize) -> some View {
        let gap: CGFloat = 9
        let compactHeader = size.width < 640

        return VStack(spacing: gap) {
            headerBar(summary: summary, compact: compactHeader)

            // 2x2 KPI Grid so Live 60m Sparkline gets generous horizontal width
            VStack(spacing: 8) {
                HStack(spacing: 8) {
                    liveBurnKPICard(summary: summary, compact: true)
                        .frame(maxWidth: .infinity, minHeight: 82, maxHeight: 82)
                    todayKPICard(summary: summary)
                        .frame(maxWidth: .infinity, minHeight: 82, maxHeight: 82)
                }
                HStack(spacing: 8) {
                    periodKPICard(summary: summary)
                        .frame(maxWidth: .infinity, minHeight: 82, maxHeight: 82)
                    cacheStreakKPICard(summary: summary)
                        .frame(maxWidth: .infinity, minHeight: 82, maxHeight: 82)
                }
            }

            usageWindows(summary, compact: true)
            liveTelemetryStrip(summary: summary, compact: true)

            UsageInspector(reset: timeRange, origin: originFilter) { dailyBarChartCard(summary: summary, compact: true, selection: $0) }
                .frame(height: min(214, max(168, size.height * 0.225)))

            UsageInspector(reset: timeRange, origin: originFilter) { heatmapCard(summary: summary, weeks: 31, compact: true, selection: $0) }
                .frame(height: 196)

            breakdownCard(summary: summary, compact: true)
                .frame(height: 265)
            UsageRequestTable(requests: summary.requestList, expansion: expansion, origin: originFilter)
                .modifier(RequestHeight(expansion: expansion, normal: max(350, size.height * 0.42)))
        }
    }

    // MARK: - Dynamic Type Reading Layout (`panelReadingWidth != nil`)

    private func readingLayout(summary: DinggaoUsageSummary) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            headerBar(summary: summary, compact: true)
            liveBurnKPICard(summary: summary, compact: false)
            todayKPICard(summary: summary)
            periodKPICard(summary: summary)
            cacheStreakKPICard(summary: summary)
            usageWindows(summary, compact: true)
            liveTelemetryStrip(summary: summary, compact: true)
            UsageInspector(reset: timeRange, origin: originFilter) { dailyBarChartCard(summary: summary, compact: true, selection: $0) }
                .frame(height: 240)
            UsageInspector(reset: timeRange, origin: originFilter) { heatmapCard(summary: summary, weeks: 26, compact: true, selection: $0) }
                .frame(height: 196)
            breakdownCard(summary: summary, compact: true)
            UsageRequestTable(requests: summary.requestList, expansion: expansion, origin: originFilter)
                .modifier(RequestHeight(expansion: expansion, normal: 440))
        }
    }

    // MARK: - Header Bar

    @ViewBuilder
    private func headerBar(summary: DinggaoUsageSummary, compact: Bool) -> some View {
        let titleBlock = HStack(spacing: 8) {
            ZStack {
                RoundedRectangle(cornerRadius: 9, style: .continuous)
                    .fill(stage.focalAccent.opacity(stage.isDark ? 0.14 : 0.10))
                    .overlay(
                        RoundedRectangle(cornerRadius: 9, style: .continuous)
                            .strokeBorder(stage.focalAccent.opacity(stage.isDark ? 0.34 : 0.24), lineWidth: 0.9)
                    )
                Image(systemName: "chart.bar.xaxis")
                    .font(.system(size: 13.5, weight: .semibold))
                    .foregroundColor(stage.accentPillForeground)
            }
            .frame(width: 30, height: 30)
            .accessibilityHidden(true)

            Text("AI 用量")
                .panelFont(size: 18, weight: .bold)
                .foregroundColor(stage.inkPrimary)
                .lineLimit(1)

            liveStatusMetaPill(summary: summary, compact: compact)

            Button {
                activeSheet = .sources(summary.sources, feed.value["updatedAt"].double ?? summary.updatedAtMs)
            } label: {
                Image(systemName: "info.circle")
                    .font(.system(size: 14, weight: .medium))
                    .foregroundColor(stage.inkSecondary)
                    .frame(width: 30, height: 30)
                    .background(Circle().fill(stage.surface))
                    .overlay(Circle().strokeBorder(stage.hairline, lineWidth: 0.85))
                    .frame(minWidth: 44, minHeight: 44)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("查看本机 AI 数据源说明")
        }

        let filtersBlock = HStack(spacing: 8) {
            segmentedControl(
                items: DinggaoUsageOriginFilter.allCases,
                selection: $selectedOrigin,
                label: \.label,
                accessibilityName: "来源范围"
            )
            segmentedControl(
                items: DinggaoUsageRange.allCases,
                selection: $selectedRange,
                label: \.label,
                accessibilityName: "时间范围"
            )
        }

        if readingWidth != nil || compact {
            VStack(alignment: .leading, spacing: 6) {
                HStack(spacing: 8) {
                    titleBlock
                    Spacer(minLength: 4)
                    if readingWidth == nil {
                        filtersBlock
                    }
                }
                if readingWidth != nil {
                    filtersBlock
                }
            }
            .frame(minHeight: 36)
        } else {
            HStack(spacing: 10) {
                titleBlock
                Spacer(minLength: 8)
                if let agent = summary.liveAgents.first {
                    liveAgentChip(agent: agent, compact: true)
                        .frame(maxWidth: 280, maxHeight: 30)
                }
                Spacer(minLength: 2)
                filtersBlock
            }
            .frame(height: 38)
        }
    }

    private func liveStatusMetaPill(summary: DinggaoUsageSummary, compact: Bool) -> some View {
        let activeCount = summary.liveAgents.count
        let isBurning = activeCount > 0 || summary.burnRatePerMin >= 100
        let text: String = {
            if compact {
                return activeCount > 0 ? "\(activeCount) 运行中 · \(summary.syncedSourceCount) 源" : "闲置 · \(summary.syncedSourceCount) 源"
            }
            if summary.waitingAgentsCount > 0 {
                return "待确认 \(summary.waitingAgentsCount) · \(activeCount) 活跃 · Mac 全机 \(summary.syncedSourceCount) 源"
            }
            if activeCount > 0 {
                return "实时 · \(activeCount) 运行中 · Mac 全机 \(summary.syncedSourceCount) 源"
            }
            return isBurning ? "实时 · 每 2 秒更新" : "闲置 · \(summary.syncedSourceCount) 源已同步"
        }()

        return HStack(spacing: 6) {
            Circle()
                .fill(summary.waitingAgentsCount > 0 ? stage.warning : (isBurning ? stage.focalAccent : stage.inkTertiary))
                .frame(width: 6.5, height: 6.5)
            Text(text)
                .panelFont(size: 11.5, weight: .medium)
                .monospacedDigit()
                .foregroundColor(stage.inkSecondary)
                .lineLimit(1)
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 5)
        .background(Capsule(style: .continuous).fill(stage.surface))
        .overlay(Capsule(style: .continuous).strokeBorder(stage.hairline, lineWidth: 0.85))
    }

    // MARK: - Row 1 KPI Cards

    private func landscapeMetrics(_ summary: DinggaoUsageSummary) -> some View {
        let totals = summary.periodTotals
        let today = summary.todayTotals
        return HStack(spacing: 0) {
            HStack(spacing: 8) {
                metric("实时速率", DinggaoUsageFormat.ratePerMin(summary.burnRatePerMin))
                DinggaoUsageSparkline60m(samples: summary.sparkline60m, isActive: summary.burnRatePerMin > 0)
                    .frame(maxWidth: .infinity, minHeight: 32, maxHeight: 32)
                    .accessibilityLabel("近一小时 " + DinggaoUsageFormat.tokens(summary.lastHourTokens))
            }.padding(.horizontal, 15).frame(maxWidth: .infinity)
            Divider().padding(.vertical, 12)
            metric("今日 Token", DinggaoUsageFormat.tokens(today.total), note: today.estimate.label(tokens: today.total))
                .padding(.horizontal, 15).frame(maxWidth: .infinity)
            Divider().padding(.vertical, 12)
            Group {
                if timeRange == .today {
                    metric("今日非缓存 Token", DinggaoUsageFormat.tokens(today.nonCached),
                           note: "输出 " + DinggaoUsageFormat.tokens(today.output))
                } else {
                    metric(timeRange.shortPeriodLabel + " Token", DinggaoUsageFormat.tokens(totals.total),
                           note: totals.estimate.label(tokens: totals.total))
                }
            }.padding(.horizontal, 15).frame(maxWidth: .infinity)
            Divider().padding(.vertical, 12)
            metric("缓存命中率", totals.cacheHitPct.map(DinggaoUsageFormat.percent) ?? "—",
                   note: "连续 \(summary.activeStreakDays) 天")
                .padding(.horizontal, 15).frame(maxWidth: .infinity)
        }
        .lineLimit(1).minimumScaleFactor(0.76)
        .dinggaoChrome(cornerRadius: 15)
    }

    private func metric(_ label: String, _ value: String, note: String? = nil) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(label).panelFont(size: 13, weight: .medium).foregroundColor(stage.inkSecondary)
            HStack(alignment: .firstTextBaseline, spacing: 7) {
                Text(value).font(.system(size: 24, weight: .bold, design: .rounded))
                    .foregroundColor(stage.inkPrimary)
                if let note {
                    Text(note).panelFont(size: 13, weight: .medium)
                        .foregroundColor(note.contains("$") ? stage.accentPillForeground : stage.inkSecondary)
                }
            }
        }
        .monospacedDigit()
        .frame(maxWidth: note == nil ? nil : .infinity, alignment: .leading)
        .accessibilityElement(children: .combine)
    }

    private func liveBurnKPICard(summary: DinggaoUsageSummary, compact: Bool) -> some View {
        let isActive = summary.burnRatePerMin >= 1 || !summary.liveAgents.isEmpty
        let rateParts = DinggaoUsageFormat.splitRatePerMin(summary.burnRatePerMin)
        let cacheLow = summary.isLiveCacheLow

        return VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 6) {
                Circle()
                    .fill(isActive ? stage.focalAccent : stage.inkTertiary)
                    .frame(width: 6.5, height: 6.5)
                Text(compact ? "实时速率 · 60m" : "实时速率 · 近 60 分钟")
                    .panelFont(size: 14, weight: .semibold)
                    .foregroundColor(stage.inkSecondary)
                    .lineLimit(1)
                Spacer(minLength: 4)
                if let liveCache = summary.lastHourCacheHitPct {
                    HStack(spacing: 3) {
                        if cacheLow {
                            Image(systemName: "exclamationmark.triangle.fill")
                                .font(.system(size: 10, weight: .semibold))
                        }
                        Text("实时缓存 \(DinggaoUsageFormat.percent(liveCache))")
                            .panelFont(size: 11, weight: .semibold)
                            .monospacedDigit()
                            .lineLimit(1)
                    }
                    .foregroundColor(cacheLow ? stage.warning : DinggaoUsagePalette.okForeground(in: stage))
                    .padding(.horizontal, 7)
                    .padding(.vertical, 2)
                    .background(
                        Capsule(style: .continuous)
                            .fill((cacheLow ? stage.warning : DinggaoUsagePalette.okForeground(in: stage)).opacity(stage.isDark ? 0.14 : 0.10))
                    )
                    .overlay(
                        Capsule(style: .continuous)
                            .strokeBorder((cacheLow ? stage.warning : DinggaoUsagePalette.okForeground(in: stage)).opacity(0.32), lineWidth: 0.8)
                    )
                } else {
                    Text(isActive ? "实时监测中" : "当前闲置")
                        .panelFont(size: 11, weight: .medium)
                        .foregroundColor(stage.inkTertiary)
                }
            }

            Spacer(minLength: 4)

            HStack(alignment: .center, spacing: 8) {
                HStack(alignment: .firstTextBaseline, spacing: 2) {
                    Text(isActive ? rateParts.number : "0")
                        .font(.system(size: compact ? 23 : 26, weight: .bold, design: .rounded))
                        .monospacedDigit()
                        .foregroundColor(stage.inkPrimary)
                    Text(isActive ? rateParts.unit : "/分")
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundColor(stage.inkSecondary)
                }
                .lineLimit(1)
                .minimumScaleFactor(0.75)

                Spacer(minLength: 4)

                DinggaoUsageSparkline60m(samples: summary.sparkline60m, isActive: isActive)
                    .frame(minWidth: compact ? 86 : 90, maxWidth: compact ? 168 : 150, minHeight: 34, maxHeight: 34)
            }

            if !compact {
                Spacer(minLength: 4)
                Text("近 1 小时 \(DinggaoUsageFormat.tokens(summary.lastHourTokens)) · 每 2 秒更新")
                    .panelFont(size: 13, weight: .medium)
                    .monospacedDigit()
                    .foregroundColor(stage.inkTertiary)
                    .lineLimit(1)
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, compact ? 7 : 8)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .dinggaoChrome(cornerRadius: 18)
        .overlay(
            RoundedRectangle(cornerRadius: 18, style: .continuous)
                .strokeBorder(stage.focalAccent.opacity(isActive ? (stage.isDark ? 0.34 : 0.24) : 0), lineWidth: 1.0)
        )
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("实时 Token 消耗速率")
        .accessibilityValue(
            isActive
                ? "\(DinggaoUsageFormat.ratePerMin(summary.burnRatePerMin))，近 1 小时 \(DinggaoUsageFormat.tokens(summary.lastHourTokens))"
                : "当前闲置"
        )
    }

    private func todayKPICard(summary: DinggaoUsageSummary) -> some View {
        let hero = DinggaoUsageFormat.splitHeroValue(summary.todayTotal)
        let extPct = Int(summary.todayExternalPct.rounded())
        let originSharePct = Int(summary.todayOriginSharePct.rounded())
        let todayAll = max(1, summary.todayCindy + summary.todayExternal)
        let cindyFrac = summary.todayTotal > 0 ? CGFloat(summary.todayCindy) / CGFloat(todayAll) : 0
        let extFrac = summary.todayTotal > 0 ? CGFloat(summary.todayExternal) / CGFloat(todayAll) : 0
        let singleShareFrac = summary.todayTotal > 0 ? CGFloat(summary.todayTotal) / CGFloat(todayAll) : 0
        let singleAccent = originFilter == .cindy
            ? DinggaoUsagePalette.seriesColor(for: .antigravity, in: stage)
            : DinggaoUsagePalette.seriesColor(for: .codex, in: stage)
        let subLine = originFilter == .all
            ? "Cindy \(DinggaoUsageFormat.tokens(summary.todayCindy)) · 外部 \(DinggaoUsageFormat.tokens(summary.todayExternal))"
            : "入 \(DinggaoUsageFormat.tokens(summary.todayTotals.input)) · 出 \(DinggaoUsageFormat.tokens(summary.todayTotals.output))"

        return VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 6) {
                Text("今日 Token")
                    .panelFont(size: 14, weight: .semibold)
                    .foregroundColor(stage.inkSecondary)
                    .lineLimit(1)
                Spacer(minLength: 4)
                if summary.todayTotal > 0 {
                    if originFilter == .all {
                        Text("外部 \(extPct)%")
                            .panelFont(size: 11, weight: .semibold)
                            .monospacedDigit()
                            .foregroundColor(stage.accentPillForeground)
                            .padding(.horizontal, 7)
                            .padding(.vertical, 2)
                            .background(Capsule(style: .continuous).fill(stage.focalAccent.opacity(stage.isDark ? 0.14 : 0.10)))
                            .overlay(Capsule(style: .continuous).strokeBorder(stage.focalAccent.opacity(stage.isDark ? 0.32 : 0.24), lineWidth: 0.75))
                    } else {
                        Text("占全机 \(originSharePct)%")
                            .panelFont(size: 11, weight: .semibold)
                            .monospacedDigit()
                            .foregroundColor(originFilter == .cindy ? stage.accentPillForeground : DinggaoUsagePalette.externalPillForeground(in: stage))
                            .padding(.horizontal, 7)
                            .padding(.vertical, 2)
                            .background(Capsule(style: .continuous).fill(originFilter == .cindy ? stage.focalAccent.opacity(stage.isDark ? 0.14 : 0.10) : DinggaoUsagePalette.externalPillBackground(in: stage)))
                            .overlay(Capsule(style: .continuous).strokeBorder(originFilter == .cindy ? stage.focalAccent.opacity(stage.isDark ? 0.32 : 0.24) : DinggaoUsagePalette.externalPillBorder(in: stage), lineWidth: 0.75))
                    }
                }
            }

            Spacer(minLength: 3)

            HStack(alignment: .firstTextBaseline, spacing: 2) {
                Text(hero.number)
                    .font(.system(size: 28, weight: .bold, design: .rounded))
                    .monospacedDigit()
                    .foregroundColor(stage.inkPrimary)
                if !hero.unit.isEmpty {
                    Text(hero.unit)
                        .font(.system(size: 13.5, weight: .semibold))
                        .foregroundColor(stage.inkSecondary)
                }
            }
            .lineLimit(1)
            .minimumScaleFactor(0.75)

            Spacer(minLength: 4)

            VStack(alignment: .leading, spacing: 5) {
                Text(subLine)
                        .minimumScaleFactor(0.78)
                    .panelFont(size: 13, weight: .medium)
                    .monospacedDigit()
                    .foregroundColor(stage.inkTertiary)
                    .lineLimit(1)
                if originFilter == .all {
                    splitHairlineBar(
                        primaryFraction: cindyFrac,
                        secondaryFraction: extFrac,
                        primaryColor: DinggaoUsagePalette.seriesColor(for: .antigravity, in: stage),
                        secondaryColor: DinggaoUsagePalette.seriesColor(for: .codex, in: stage)
                    )
                } else {
                    splitHairlineBar(
                        primaryFraction: singleShareFrac,
                        secondaryFraction: 0,
                        primaryColor: singleAccent,
                        secondaryColor: .clear
                    )
                }
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 7)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .dinggaoChrome(cornerRadius: 18)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("今日 Token 消耗")
        .accessibilityValue("\(DinggaoUsageFormat.tokens(summary.todayTotal))，\(subLine)")
    }

    private func periodKPICard(summary: DinggaoUsageSummary) -> some View {
        // When `今日` is selected, Card 2 already shows Today Total — repurpose Card 3 into
        // Today Non-Cached (Effective) Tokens so both KPI slots carry distinct, high-value telemetry.
        if timeRange == .today {
            let eff = summary.todayTotals.nonCached
            let hero = DinggaoUsageFormat.splitHeroValue(eff)
            let effDenom = max(1, eff)
            let inFrac = eff > 0 ? CGFloat(summary.todayTotals.input + summary.todayTotals.cacheWrite) / CGFloat(effDenom) : 0
            let outFrac = eff > 0 ? CGFloat(summary.todayTotals.output) / CGFloat(effDenom) : 0
            let nonCachedPct = summary.todayTotal > 0 ? Double(eff) * 100.0 / Double(summary.todayTotal) : 0
            let subLine = summary.todayTotals.cacheWrite > 0
                ? "入 \(DinggaoUsageFormat.tokens(summary.todayTotals.input)) · 缓写 \(DinggaoUsageFormat.tokens(summary.todayTotals.cacheWrite))"
                : "入 \(DinggaoUsageFormat.tokens(summary.todayTotals.input)) · 占总计 \(DinggaoUsageFormat.percent(nonCachedPct))"

            return AnyView(
                VStack(alignment: .leading, spacing: 0) {
                    HStack(spacing: 6) {
                        Text("今日有效 Token")
                            .panelFont(size: 14, weight: .semibold)
                            .foregroundColor(stage.inkSecondary)
                            .lineLimit(1)
                        Spacer(minLength: 4)
                        Text("输出 \(DinggaoUsageFormat.tokens(summary.todayTotals.output))")
                            .panelFont(size: 13, weight: .medium)
                            .monospacedDigit()
                            .foregroundColor(stage.inkTertiary)
                            .lineLimit(1)
                    }

                    Spacer(minLength: 3)

                    HStack(alignment: .firstTextBaseline, spacing: 2) {
                        Text(hero.number)
                            .font(.system(size: 28, weight: .bold, design: .rounded))
                            .monospacedDigit()
                            .foregroundColor(stage.inkPrimary)
                        if !hero.unit.isEmpty {
                            Text(hero.unit)
                                .font(.system(size: 13.5, weight: .semibold))
                                .foregroundColor(stage.inkSecondary)
                        }
                    }
                    .lineLimit(1)
                    .minimumScaleFactor(0.75)

                    Spacer(minLength: 4)

                    VStack(alignment: .leading, spacing: 5) {
                        Text(subLine)
                        .minimumScaleFactor(0.78)
                            .panelFont(size: 13, weight: .medium)
                            .monospacedDigit()
                            .foregroundColor(stage.inkTertiary)
                            .lineLimit(1)
                        splitHairlineBar(
                            primaryFraction: inFrac,
                            secondaryFraction: outFrac,
                            primaryColor: DinggaoUsagePalette.seriesColor(for: .antigravity, in: stage),
                            secondaryColor: DinggaoUsagePalette.seriesColor(for: .plugin, in: stage)
                        )
                    }
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 7)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                .dinggaoChrome(cornerRadius: 18)
                .accessibilityElement(children: .ignore)
                .accessibilityLabel("今日有效非缓存 Token")
                .accessibilityValue("\(DinggaoUsageFormat.tokens(eff))，输出 \(DinggaoUsageFormat.tokens(summary.todayTotals.output))，\(subLine)")
            )
        }

        let hero = DinggaoUsageFormat.splitHeroValue(summary.periodTotals.total)
        let denom = max(1, summary.periodCindy + summary.periodExternal)
        let cindyFrac = summary.periodTotals.total > 0 ? CGFloat(summary.periodCindy) / CGFloat(denom) : 0
        let extFrac = summary.periodTotals.total > 0 ? CGFloat(summary.periodExternal) / CGFloat(denom) : 0
        let singleShareFrac = summary.periodTotals.total > 0 ? CGFloat(summary.periodTotals.total) / CGFloat(denom) : 0
        let singleAccent = originFilter == .cindy
            ? DinggaoUsagePalette.seriesColor(for: .antigravity, in: stage)
            : DinggaoUsagePalette.seriesColor(for: .codex, in: stage)
        let subLine = originFilter == .all
            ? "Cindy \(DinggaoUsageFormat.tokens(summary.periodCindy)) · 外部 \(DinggaoUsageFormat.tokens(summary.periodExternal))"
            : "占全机 \(DinggaoUsageFormat.percent(summary.periodOriginSharePct)) · 入 \(DinggaoUsageFormat.tokens(summary.periodTotals.input)) · 出 \(DinggaoUsageFormat.tokens(summary.periodTotals.output))"

        return AnyView(
            VStack(alignment: .leading, spacing: 0) {
                HStack(spacing: 6) {
                    Text(timeRange.windowTitle)
                        .panelFont(size: 14, weight: .semibold)
                        .foregroundColor(stage.inkSecondary)
                        .lineLimit(1)
                    Spacer(minLength: 4)
                    Text("日均 \(DinggaoUsageFormat.tokens(summary.periodDailyAverage))")
                        .panelFont(size: 13, weight: .medium)
                        .monospacedDigit()
                        .foregroundColor(stage.inkTertiary)
                        .lineLimit(1)
                }

                Spacer(minLength: 3)

                HStack(alignment: .firstTextBaseline, spacing: 2) {
                    Text(hero.number)
                        .font(.system(size: 28, weight: .bold, design: .rounded))
                        .monospacedDigit()
                        .foregroundColor(stage.inkPrimary)
                    if !hero.unit.isEmpty {
                        Text(hero.unit)
                            .font(.system(size: 13.5, weight: .semibold))
                            .foregroundColor(stage.inkSecondary)
                    }
                }
                .lineLimit(1)
                .minimumScaleFactor(0.75)

                Spacer(minLength: 4)

                VStack(alignment: .leading, spacing: 5) {
                    Text(subLine)
                        .minimumScaleFactor(0.78)
                        .panelFont(size: 13, weight: .medium)
                        .monospacedDigit()
                        .foregroundColor(stage.inkTertiary)
                        .lineLimit(1)
                    if originFilter == .all {
                        splitHairlineBar(
                            primaryFraction: cindyFrac,
                            secondaryFraction: extFrac,
                            primaryColor: DinggaoUsagePalette.seriesColor(for: .antigravity, in: stage),
                            secondaryColor: DinggaoUsagePalette.seriesColor(for: .codex, in: stage)
                        )
                    } else {
                        splitHairlineBar(
                            primaryFraction: singleShareFrac,
                            secondaryFraction: 0,
                            primaryColor: singleAccent,
                            secondaryColor: .clear
                        )
                    }
                }
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 7)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .dinggaoChrome(cornerRadius: 18)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(timeRange.windowTitle)
            .accessibilityValue("\(DinggaoUsageFormat.tokens(summary.periodTotals.total))，日均 \(DinggaoUsageFormat.tokens(summary.periodDailyAverage))，\(subLine)")
        )
    }

    private func cacheStreakKPICard(summary: DinggaoUsageSummary) -> some View {
        let hitPct = summary.periodTotals.cacheHitPct
        let hitFrac = CGFloat(min(1, max(0, (hitPct ?? 0) / 100.0)))

        return VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 6) {
                Text("缓存命中率")
                    .panelFont(size: 14, weight: .semibold)
                    .foregroundColor(stage.inkSecondary)
                    .lineLimit(1)
                Spacer(minLength: 4)
                Text("连续 \(summary.activeStreakDays) 天")
                    .panelFont(size: 13, weight: .medium)
                    .monospacedDigit()
                    .foregroundColor(stage.inkTertiary)
                    .lineLimit(1)
            }

            Spacer(minLength: 3)

            HStack(alignment: .firstTextBaseline, spacing: 2) {
                Text(hitPct.map { String(format: "%.1f", $0) } ?? "—")
                    .font(.system(size: 28, weight: .bold, design: .rounded))
                    .monospacedDigit()
                    .foregroundColor(stage.inkPrimary)
                if hitPct != nil {
                    Text("%")
                        .font(.system(size: 13.5, weight: .semibold))
                        .foregroundColor(stage.inkSecondary)
                }
            }
            .lineLimit(1)
            .minimumScaleFactor(0.75)

            Spacer(minLength: 4)

            VStack(alignment: .leading, spacing: 5) {
                Text("缓读 \(DinggaoUsageFormat.tokens(summary.periodTotals.cacheRead)) · \(summary.distinctModelCount) 模型")
                    .panelFont(size: 13, weight: .medium)
                    .monospacedDigit()
                    .foregroundColor(stage.inkTertiary)
                    .lineLimit(1)
                splitHairlineBar(
                    primaryFraction: hitFrac,
                    secondaryFraction: 0,
                    primaryColor: DinggaoUsagePalette.seriesColor(for: .plugin, in: stage),
                    secondaryColor: .clear
                )
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 7)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .dinggaoChrome(cornerRadius: 18)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("缓存命中率与连续活跃天数")
        .accessibilityValue("\(hitPct.map(DinggaoUsageFormat.percent) ?? "无数据")，连续活跃 \(summary.activeStreakDays) 天，最长 \(summary.longestStreakDays) 天")
    }

    private func splitHairlineBar(
        primaryFraction: CGFloat,
        secondaryFraction: CGFloat,
        primaryColor: Color,
        secondaryColor: Color
    ) -> some View {
        GeometryReader { g in
            let w = max(1, g.size.width)
            let p = min(1, max(0, primaryFraction))
            let s = min(1 - p, max(0, secondaryFraction))
            let gap: CGFloat = (p > 0.01 && s > 0.01) ? 1.5 : 0
            ZStack(alignment: .leading) {
                Capsule(style: .continuous)
                    .fill(stage.isDark ? Color.white.opacity(0.07) : Color(panelHex: "0F172A").opacity(0.07))
                HStack(spacing: gap) {
                    if p > 0.005 {
                        Capsule(style: .continuous)
                            .fill(primaryColor)
                            .frame(width: max(3, (w - gap) * p))
                    }
                    if s > 0.005 {
                        Capsule(style: .continuous)
                            .fill(secondaryColor)
                            .frame(width: max(3, (w - gap) * s))
                    }
                }
            }
        }
        .frame(height: 3)
        .accessibilityHidden(true)
    }

    // MARK: - Provider quotas

    private struct QuotaRefreshButton: View {
        @ObservedObject var feed: PanelFeed
        let model: PanelModel
        @State private var sending = false

        var body: some View {
            let busy = sending || feed.value["quotaRefreshing"].bool()
            Button {
                sending = true
                model.send("quotas/refresh") { reply in
                    sending = false
                    if reply["ok"].bool() { model.show("已请求刷新额度") }
                }
            } label: {
                Group {
                    if busy {
                        ProgressView().controlSize(.small)
                    } else {
                        Image(systemName: "arrow.clockwise").font(.system(size: 14, weight: .semibold))
                    }
                }
                .frame(width: 36, height: 32)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .disabled(busy)
            .accessibilityLabel(busy ? "正在刷新额度" : "手动刷新额度")
        }
    }

    private var quotaMenu: some View {
        HStack(spacing: 2) {
            Menu {
                Toggle("显示 Claude 与 Claude/GPT 额度", isOn: $showClaudeQuota)
            } label: {
                HStack(spacing: 5) {
                    Text("供应商")
                    Image(systemName: "chevron.down").font(.system(size: 10, weight: .semibold))
                }
                .contentShape(Rectangle())
            }
            .accessibilityLabel("显示或隐藏 Claude 额度")
            QuotaRefreshButton(feed: feed, model: model)
        }
        .foregroundColor(stage.accentPillForeground)
        .frame(width: 107, alignment: .leading)
    }

    private func quotaSync(_ cycle: DinggaoQuotaCycle?, compact: Bool) -> some View {
        // The snapshot can stop changing entirely while the connection is down.
        TimelineView(.periodic(from: .now, by: 5)) { tick in
            let passive = cycle?.passiveSample == true
            let stale = cycle?.isSyncOverdue(at: tick.date.addingTimeInterval(model.agentOffset)) == true
            let time = cycle?.syncLabel ?? "—"
            let prefix = passive ? "最近采样 " : "额度同步 "
            VStack(alignment: .leading, spacing: 1) {
                Text(compact ? prefix + time : time)
                    .panelFont(size: 12, weight: .medium)
                    .lineLimit(1).minimumScaleFactor(0.76)
                if stale {
                    Label("同步超时", systemImage: "exclamationmark.triangle.fill")
                        .labelStyle(.titleAndIcon)
                        .panelFont(size: 10, weight: .semibold)
                        .lineLimit(1).minimumScaleFactor(0.8)
                }
            }
            .foregroundColor(stale ? .orange : stage.inkSecondary)
            .accessibilityElement(children: .combine)
            .accessibilityLabel(prefix + time + (stale ? "，已超过三分钟未更新" : ""))
        }
    }

    private func usageWindows(_ summary: DinggaoUsageSummary, compact: Bool) -> some View {
        let cycles = summary.quotaCycles.filter { showClaudeQuota || !$0.isClaudePool }
        let providers = cycles.reduce(into: [String]()) { list, cycle in
            if !list.contains(cycle.provider) { list.append(cycle.provider) }
        }
        return VStack(spacing: compact ? 6 : 0) {
            if providers.isEmpty {
                HStack {
                    quotaMenu
                    Text(summary.quotaCycles.isEmpty ? "暂未获取供应商重置周期" : "Claude 额度已隐藏")
                    Spacer()
                }
            } else if compact {
                HStack { quotaMenu; Spacer(); Text("按额度周期") }
                ForEach(providers, id: \.self) { provider in
                    HStack {
                        quotaProviderName(provider)
                        Spacer(minLength: 4)
                        quotaSync(cycles.first { $0.provider == provider }, compact: true)
                    }
                    ForEach(cycles.filter { $0.provider == provider }, id: \.seconds) { cycle in
                        VStack(spacing: 3) {
                            HStack {
                                Text(cycle.seconds == 18_000 ? "本轮 5 小时" : "本周额度周期")
                                Text("剩余")
                                quotaPercent(cycle)
                                Spacer()
                                if !cycle.resetLabel.isEmpty {
                                    Text((cycle.startLabel.isEmpty ? "" : cycle.startLabel + " 起 · ") + cycle.resetLabel + " 重置").panelFont(size: 12, weight: .medium)
                                }
                            }
                            HStack(alignment: .top, spacing: 12) {
                                cycleAmounts(cycle, showLabels: true)
                            }
                        }
                    }
                }
            } else {
                HStack(spacing: 10) {
                    quotaMenu
                    Text("额度同步").frame(width: 58, alignment: .leading)
                    cycleColumns(title: "5 小时剩余")
                    Divider()
                    cycleColumns(title: "周额度剩余")
                }
                .panelFont(size: 12, weight: .semibold)
                .frame(height: 32)
                Rectangle().fill(stage.hairline).frame(height: 1)
                ForEach(providers, id: \.self) { name in
                    HStack(spacing: 10) {
                        quotaProviderName(name).frame(width: 107, alignment: .leading)
                        quotaSync(cycles.first { $0.provider == name }, compact: false)
                            .frame(width: 58, alignment: .leading)
                        cycleColumns(cycle: cycles.first { $0.provider == name && $0.seconds == 18_000 })
                        Divider()
                        cycleColumns(cycle: cycles.first { $0.provider == name && $0.seconds == 604_800 })
                    }
                    .frame(height: 38)
                }
            }
            if let tokens = summary.piUltraMonthTokens {
                Divider()
                VStack(alignment: .leading, spacing: 3) {
                    HStack(spacing: 10) {
                        Text("Pi · Google AI Ultra").foregroundColor(stage.inkPrimary)
                        Text("本机本月 " + DinggaoUsageFormat.tokens(tokens) + " Token")
                            .foregroundColor(stage.accentPillForeground)
                        Spacer(minLength: 0)
                        if !compact { Text("自然月统计 · 不占 AG 额度 · 账户余量未提供") }
                    }
                    if compact { Text("自然月统计 · 不占 AG 额度 · 账户余量未提供") }
                }
                .padding(.vertical, 5)
            }
        }
        .panelFont(size: 13, weight: .medium)
        .monospacedDigit()
        .foregroundColor(stage.inkSecondary)
        .lineLimit(compact ? nil : 1)
        .minimumScaleFactor(1)
        .padding(.horizontal, 14).padding(.vertical, compact ? 10 : 5)
        .dinggaoChrome(cornerRadius: 15)
        .accessibilityHint("按供应商重置时间汇总本机全部来源。预计剩余按本轮已用量和已用比例推算，美元按模型公开单价估算。")
    }

    private func quotaProviderName(_ name: String) -> some View {
        Text(name)
            .panelFont(size: 13, weight: .semibold)
            .foregroundColor(stage.inkPrimary)
    }

    private func quotaPercent(_ cycle: DinggaoQuotaCycle) -> some View {
        let tint = cycle.remainingPercent <= 10 ? stage.danger :
            (cycle.remainingPercent <= 25 ? stage.warning : stage.accentPillForeground)
        return Text(DinggaoUsageFormat.percent(cycle.remainingPercent))
            .panelFont(size: 13, weight: .semibold)
            .monospacedDigit()
            .foregroundColor(tint)
            .padding(.vertical, 2)
            .frame(minWidth: 58)
            .background(Capsule().fill(tint.opacity(0.10)))
    }

    // Both layouts use the same two lines. Long prices can wrap in compact
    // layouts without scaling a single provider's figures independently.
    @ViewBuilder
    private func cycleAmounts(_ cycle: DinggaoQuotaCycle, showLabels: Bool) -> some View {
        cycleAmount(showLabels ? "已用" : nil, cycle.usedTokens,
                    price: cycle.estimate.label(tokens: cycle.usedTokens ?? 0),
                    missing: cycle.resetLabel.isEmpty ? "暂无重置时间" : "无本机记录")
        cycleAmount(showLabels ? "预计剩余" : nil, cycle.remainingTokens,
                    price: cycle.remainingPriceLabel, missing: cycle.lowSample ? "样本过少" : "—")
    }

    private func cycleAmount(_ label: String?, _ tokens: Int64?, price: String, missing: String) -> some View {
        VStack(alignment: .leading, spacing: 1) {
            if let label { Text(label).panelFont(size: 12, weight: .medium) }
            if let tokens {
                Text(DinggaoUsageFormat.tokens(tokens))
                    .panelFont(size: 14, weight: .semibold)
                    .foregroundColor(stage.inkPrimary)
                Text(price).panelFont(size: 12, weight: .medium)
            } else {
                Text(missing).panelFont(size: 12, weight: .medium)
            }
        }
        .monospacedDigit()
        .fixedSize(horizontal: false, vertical: true)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func cycleColumns(title: String? = nil, cycle: DinggaoQuotaCycle? = nil) -> some View {
        HStack(spacing: 5) {
            if let title {
                Text(title).foregroundColor(stage.inkPrimary).frame(width: 64, alignment: .leading)
                Text("已用").frame(maxWidth: .infinity, alignment: .leading)
                Text("预计剩余").frame(maxWidth: .infinity, alignment: .leading)
                Text("周期起止").frame(width: 82, alignment: .trailing)
            } else if let cycle {
                quotaPercent(cycle).frame(width: 64, alignment: .leading)
                cycleAmounts(cycle, showLabels: false)
                VStack(alignment: .trailing, spacing: 1) {
                    if !cycle.startLabel.isEmpty { Text(cycle.startLabel).foregroundColor(stage.inkTertiary) }
                    Text(cycle.resetLabel)
                }
                .panelFont(size: 12, weight: .medium)
                .frame(width: 82, alignment: .trailing)
                .accessibilityElement(children: .ignore)
                .accessibilityLabel("周期开始 " + cycle.startLabel + "，重置 " + cycle.resetLabel)
            } else {
                Text("未提供该周期").foregroundColor(stage.inkTertiary)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .combine)
    }

    private func liveTelemetryStrip(summary: DinggaoUsageSummary, compact: Bool) -> some View {
        let visibleAgents = Array(summary.liveAgents.prefix(2))
        let overflowCount = max(0, summary.liveAgents.count - visibleAgents.count)

        return HStack(spacing: 8) {
            // Left tag
            HStack(spacing: 5) {
                Image(systemName: summary.liveAgents.isEmpty ? "waveform.path" : "waveform.path.ecg")
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundColor(summary.liveAgents.isEmpty ? stage.inkTertiary : stage.focalAccent)
                Text("活跃")
                    .panelFont(size: 11.5, weight: .semibold)
                    .foregroundColor(stage.inkSecondary)
            }
            .padding(.trailing, 6)
            .overlay(alignment: .trailing) {
                Rectangle().fill(stage.hairline).frame(width: 1, height: 16)
            }

            if visibleAgents.isEmpty {
                Text(summary.recentIdleNote)
                    .panelFont(size: 12, weight: .medium)
                    .foregroundColor(stage.inkSecondary)
                    .lineLimit(1)
                Spacer(minLength: 4)
            } else {
                HStack(spacing: 7) {
                    ForEach(visibleAgents) { agent in
                        liveAgentChip(agent: agent, compact: compact)
                    }
                    if overflowCount > 0 {
                        Text("+\(overflowCount)")
                            .panelFont(size: 11, weight: .semibold)
                            .monospacedDigit()
                            .foregroundColor(stage.inkSecondary)
                            .padding(.horizontal, 7)
                            .padding(.vertical, 4)
                            .background(Capsule(style: .continuous).fill(stage.insetSurface))
                            .overlay(Capsule(style: .continuous).strokeBorder(stage.hairline, lineWidth: 0.8))
                    }
                }
                Spacer(minLength: 4)
            }

            if let quota = summary.tightestQuota(showClaude: showClaudeQuota) {
                tightestQuotaPill(quota: quota, compact: compact)
            }
        }
        .padding(.horizontal, 12)
        .frame(height: compact ? 40 : 44)
        .dinggaoChrome(cornerRadius: 14)
    }

    private func liveAgentChip(agent: DinggaoUsageLiveAgent, compact: Bool) -> some View {
        let isWaiting = agent.status == .waiting
        let accent = isWaiting ? stage.warning : DinggaoUsagePalette.seriesColor(for: agent.family, in: stage)
        let shape = RoundedRectangle(cornerRadius: 10, style: .continuous)

        let metaParts: [String] = {
            var p: [String] = []
            if isWaiting {
                p.append("待确认")
            } else if !compact && !agent.model.isEmpty {
                p.append(agent.model)
            }
            if let ctx = agent.contextFill {
                p.append("\(Int((ctx * 100).rounded()))%")
            }
            if let rate = agent.ratePerMin, rate >= 100 {
                p.append(DinggaoUsageFormat.ratePerMin(rate))
            } else if !compact && !agent.lastTool.isEmpty && !isWaiting {
                p.append("\(agent.lastTool)()")
            }
            return p
        }()

        let canJumpWork = model.pages.contains { $0.id == "work" }
        let chipBody = VStack(spacing: 0) {
            HStack(spacing: 5) {
                Image(systemName: isWaiting ? "exclamationmark.circle.fill" : agent.family.symbolName)
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundColor(accent)

                Text(agent.title)
                    .panelFont(size: 12, weight: .semibold)
                    .foregroundColor(stage.inkPrimary)
                    .lineLimit(1)

                originCapsule(agent.isCindy ? "Cindy" : "外部", isCindy: agent.isCindy)

                if !metaParts.isEmpty {
                    Text(metaParts.joined(separator: " · "))
                        .panelFont(size: 11, weight: .medium)
                        .monospacedDigit()
                        .foregroundColor(isWaiting ? stage.warning : stage.inkSecondary)
                        .lineLimit(1)
                }
            }
            .padding(.horizontal, 8)
            .padding(.top, 5)
            .padding(.bottom, 4)

            // 2.5pt context window hairline along bottom edge of chip
            GeometryReader { g in
                let fill = CGFloat(min(1, max(0, agent.contextFill ?? 0)))
                ZStack(alignment: .leading) {
                    Rectangle().fill(stage.isDark ? Color.white.opacity(0.06) : Color(panelHex: "0F172A").opacity(0.06))
                    if fill > 0.01 {
                        Rectangle()
                            .fill(fill >= 0.90 ? stage.danger : accent)
                            .frame(width: max(3, g.size.width * fill))
                    }
                }
            }
            .frame(height: 2.5)
        }
        .background(shape.fill(stage.insetSurface))
        .clipShape(shape)
        .overlay(shape.strokeBorder(isWaiting ? stage.warning.opacity(0.40) : stage.hairline, lineWidth: 0.85))
        .contentShape(Rectangle())

        return Button {
            if canJumpWork {
                model.select("work", manual: true)
            }
        } label: {
            chipBody
        }
        .buttonStyle(.plain)
        .disabled(!canJumpWork)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(agent.title)，\(agent.isCindy ? "Cindy" : "外部")")
        .accessibilityValue(metaParts.joined(separator: "，"))
        .accessibilityHint(canJumpWork ? "点按前往会话页" : "")
    }

    private func tightestQuotaPill(quota: DinggaoUsageTightestQuota, compact: Bool) -> some View {
        let isAlert = quota.severity != .normal
        let canJumpQuotas = model.pages.contains { $0.id == "ai" }
        let tint: Color = {
            switch quota.severity {
            case .normal: return stage.inkSecondary
            case .warning: return stage.warning
            case .critical: return stage.danger
            }
        }()
        let pctStr = String(format: "%.0f%%", quota.percent.rounded())
        let label = compact
            ? "\(quota.providerName) \(quota.limitLabel) · \(pctStr)"
            : "最紧额度 \(quota.providerName) \(quota.limitLabel) · \(pctStr)"

        let pillBody = HStack(spacing: 5) {
            Image(systemName: isAlert ? "exclamationmark.triangle.fill" : "gauge")
                .font(.system(size: 11, weight: .semibold))
                .foregroundColor(tint)
            Text(label)
                .panelFont(size: 11.5, weight: .semibold)
                .monospacedDigit()
                .foregroundColor(isAlert ? tint : stage.inkPrimary)
                .lineLimit(1)
            if !quota.resetShort.isEmpty {
                Text(quota.resetShort)
                    .panelFont(size: 11, weight: .medium)
                    .monospacedDigit()
                    .foregroundColor(isAlert ? tint.opacity(0.9) : stage.inkTertiary)
                    .lineLimit(1)
            }
            if canJumpQuotas {
                Image(systemName: "chevron.right")
                    .font(.system(size: 9.5, weight: .semibold))
                    .foregroundColor(isAlert ? tint.opacity(0.75) : stage.inkTertiary)
            }
        }
        .padding(.horizontal, 9)
        .padding(.vertical, 5)
        .background(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .fill(isAlert ? tint.opacity(stage.isDark ? 0.14 : 0.10) : stage.insetSurface)
        )
        .overlay(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .strokeBorder(isAlert ? tint.opacity(stage.isDark ? 0.36 : 0.28) : stage.hairline, lineWidth: 0.85)
        )
        .contentShape(Rectangle())

        return Button {
            if canJumpQuotas {
                model.select("ai", manual: true)
            }
        } label: {
            pillBody
        }
        .buttonStyle(.plain)
        .disabled(!canJumpQuotas)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("最紧额度提示")
        .accessibilityValue("\(quota.providerName) \(quota.limitLabel) 已用 \(pctStr)\(quota.resetShort.isEmpty ? "" : "，\(quota.resetShort) 后重置")")
        .accessibilityHint(canJumpQuotas ? "点按前往额度页" : "")
    }

    // MARK: - Row 3 Left Top: Stacked Bar Chart Card

    private func dailyBarChartCard(summary: DinggaoUsageSummary, compact: Bool, selection: Binding<Int?>) -> some View {
        let scrubbedCol: DinggaoUsageBarColumn? = selection.wrappedValue.flatMap {
            summary.barColumns.indices.contains($0) ? summary.barColumns[$0] : nil
        }

        return VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 8) {
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Text(summary.isHourlyBars ? "今日分时 Token 消耗" : "每日 Token 消耗")
                        .panelFont(size: 14, weight: .semibold)
                        .foregroundColor(stage.inkPrimary)
                    Text("按工具堆叠")
                        .panelFont(size: 11.5, weight: .medium)
                        .foregroundColor(stage.inkTertiary)
                }
                Spacer(minLength: 4)

                if let col = scrubbedCol {
                    HStack(spacing: 6) {
                        Text(col.fullLabel)
                            .foregroundColor(stage.accentPillForeground)
                        Text(DinggaoUsageFormat.tokens(col.total))
                            .foregroundColor(stage.inkPrimary)
                        if !compact && !col.topSummary.isEmpty {
                            Text(col.topSummary)
                                .foregroundColor(stage.inkSecondary)
                                .lineLimit(1)
                        }
                    }
                    .panelFont(size: 11.5, weight: .semibold)
                    .monospacedDigit()
                    .padding(.horizontal, 9)
                    .padding(.vertical, 3)
                    .background(Capsule(style: .continuous).fill(stage.insetSurface))
                    .overlay(Capsule(style: .continuous).strokeBorder(stage.focalAccent.opacity(0.35), lineWidth: 0.85))
                } else {
                    Text(
                        summary.barPeakTotal > 0
                            ? (summary.isHourlyBars
                                ? "峰值 \(DinggaoUsageFormat.tokens(summary.barPeakTotal)) · 时均 \(DinggaoUsageFormat.tokens(summary.barAverage)) · \(summary.barActiveBuckets)h"
                                : "峰值 \(DinggaoUsageFormat.tokens(summary.barPeakTotal)) · 日均 \(DinggaoUsageFormat.tokens(summary.barAverage))")
                            : "暂无数据"
                    )
                    .panelFont(size: 11.5, weight: .medium)
                    .monospacedDigit()
                    .foregroundColor(stage.inkTertiary)
                    .lineLimit(1)
                }
            }

            DinggaoUsageStackedBarChart(
                columns: summary.barColumns,
                ceiling: summary.barCeiling,
                isHourly: summary.isHourlyBars,
                scrubbedIndex: selection
            )
            .frame(maxWidth: .infinity, maxHeight: .infinity)

            // Series Legend
            HStack(spacing: 10) {
                HStack(spacing: 11) {
                    ForEach(DinggaoUsageFamily.allCases, id: \.self) { fam in
                        HStack(spacing: 4) {
                            RoundedRectangle(cornerRadius: 2.5, style: .continuous)
                                .fill(DinggaoUsagePalette.seriesColor(for: fam, in: stage))
                                .frame(width: 8, height: 8)
                            Text(fam.legendTitle)
                                .panelFont(size: 11, weight: .medium)
                                .foregroundColor(stage.inkSecondary)
                                .lineLimit(1)
                        }
                    }
                }
                Spacer(minLength: 4)
                if !compact {
                    Text(summary.isHourlyBars ? "点按或滑动查分时明细" : "点按或滑动查单日明细")
                        .panelFont(size: 11, weight: .medium)
                        .foregroundColor(stage.inkTertiary)
                }
            }
            .padding(.top, 5)
            .overlay(alignment: .top) {
                Rectangle().fill(stage.hairline).frame(height: 0.75)
            }
        }
        .padding(.horizontal, 15)
        .padding(.top, 12)
        .padding(.bottom, 10)
        .dinggaoChrome(cornerRadius: 18)
    }

    // MARK: - Row 3 Left Bottom: Activity Heatmap Card

    private func heatmapCard(summary: DinggaoUsageSummary, weeks: Int, compact: Bool, selection: Binding<DinggaoUsageHeatmapCell?>) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 8) {
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Text("活跃热力图")
                        .panelFont(size: 16, weight: .semibold)
                        .foregroundColor(stage.inkPrimary)
                    if let id = selection.wrappedValue?.id, let hit = summary.heatmapCells.first(where: { $0.id == id }) {
                        Text("\(DinggaoUsageFormat.chineseDayLabel(hit.day)) · \(hit.tokens.formatted()) Token")
                            .panelFont(size: 13, weight: .semibold)
                            .monospacedDigit()
                            .foregroundColor(stage.accentPillForeground)
                            .lineLimit(1).minimumScaleFactor(0.8)
                    } else {
                        Text("近 \(weeks) 周 · 每日 Token")
                            .panelFont(size: 13, weight: .medium)
                            .foregroundColor(stage.inkTertiary)
                            .lineLimit(1)
                    }
                }
                Spacer(minLength: 4)
                HStack(spacing: 3.5) {
                    Text("少")
                        .panelFont(size: 13, weight: .medium)
                        .foregroundColor(stage.inkTertiary)
                    ForEach(0..<5, id: \.self) { lvl in
                        RoundedRectangle(cornerRadius: 2, style: .continuous)
                            .fill(DinggaoUsagePalette.heatmapColor(level: lvl, in: stage))
                            .frame(width: 11, height: 11)
                    }
                    Text("多")
                        .panelFont(size: 13, weight: .medium)
                        .foregroundColor(stage.inkTertiary)
                }
                .accessibilityHidden(true)
            }

            DinggaoUsageHeatmapView(
                cells: summary.heatmapCells,
                selectedCell: selection
            )
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .padding(.horizontal, 15)
        .padding(.vertical, compact ? 7 : 11)
        .background { Color.clear.dinggaoChrome(cornerRadius: 18) }
    }

    // MARK: - Row 3 Right: Breakdown Card (By Tool / By Model)

    @ViewBuilder
    private func subagentUsage(_ summary: DinggaoUsageSummary) -> some View {
        if summary.subagentTokens > 0 {
            HStack(spacing: 6) {
                Text("含 Cindy 子代理 \(DinggaoUsageFormat.tokens(summary.subagentTokens))")
                Spacer(minLength: 0)
                Text("估算补入 \(DinggaoUsageFormat.tokens(summary.subagentRecoveredTokens))")
                    .foregroundColor(stage.accentPillForeground)
            }
            .panelFont(size: 12, weight: .medium)
            .monospacedDigit()
            .foregroundColor(stage.inkSecondary)
            .lineLimit(1)
            .minimumScaleFactor(0.78)
            .accessibilityElement(children: .combine)
            .accessibilityHint("按日、工具和模型比较本机日志与 Cindy 账本，补入量已计入总量。")
        }
    }

    private func breakdownCard(summary: DinggaoUsageSummary, compact: Bool) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 8) {
                Text("消耗构成")
                    .panelFont(size: 14, weight: .semibold)
                    .foregroundColor(stage.inkPrimary)
                Spacer(minLength: 4)
                segmentedControl(
                    items: DinggaoUsageBreakdownMode.allCases,
                    selection: $breakdownMode,
                    label: \.label,
                    accessibilityName: "统计维度",
                    slim: true
                )
            }
            .padding(.bottom, 9)

            // Proportional Composition Bar
            GeometryReader { g in
                let w = max(1, g.size.width)
                let shares = summary.familyShares
                let totalGap = CGFloat(max(0, shares.count - 1)) * 2.0
                let usableW = max(1, w - totalGap)
                HStack(spacing: 2) {
                    if shares.isEmpty {
                        RoundedRectangle(cornerRadius: 3, style: .continuous)
                            .fill(stage.isDark ? Color.white.opacity(0.07) : Color(panelHex: "0F172A").opacity(0.07))
                    } else {
                        ForEach(shares.indices, id: \.self) { i in
                            let item = shares[i]
                            RoundedRectangle(cornerRadius: 3, style: .continuous)
                                .fill(DinggaoUsagePalette.seriesColor(for: item.family, in: stage))
                                .frame(width: max(3, usableW * CGFloat(item.sharePct / 100.0)))
                        }
                    }
                }
            }
            .frame(height: 8)
            .padding(.bottom, 9)
            .accessibilityHidden(true)

            subagentUsage(summary).padding(.bottom, 5)

            // Column micro-header
            HStack {
                Text(breakdownMode == .tools ? "工具 / 归属（蓝点 = 活跃）" : "模型 / 归属（蓝点 = 活跃）")
                Spacer()
                Text("\(timeRange.shortPeriodLabel) / 占比")
            }
            .panelFont(size: 11, weight: .semibold)
            .foregroundColor(stage.inkTertiary)
            .padding(.bottom, 5)
            .overlay(alignment: .bottom) {
                Rectangle().fill(stage.hairline).frame(height: 0.75)
            }

            if summary.breakdownRows.isEmpty {
                CardEmpty("当前筛选条件下暂无消耗记录", "tray")
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                PanelList {
                    LazyVStack(spacing: compact ? 6 : 7) {
                        ForEach(summary.breakdownRows) { row in
                            Button {
                                activeSheet = .rowDetail(row, timeRange, breakdownMode)
                            } label: {
                                breakdownRowView(row: row, maxSharePct: summary.maxBreakdownSharePct)
                            }
                            .buttonStyle(.plain)
                        }
                    }
                    .padding(.top, 8)
                    .padding(.bottom, 2)
                }
            }

            // Footer hint & full breakdown action
            HStack(spacing: 6) {
                Text("已按会话 ID 去重 · 区分 Cindy 与外部工具")
                    .panelFont(size: 11, weight: .medium)
                    .foregroundColor(stage.inkTertiary)
                    .lineLimit(1)
                    .padding(.vertical, 6)
                Spacer(minLength: 4)
                Button {
                    openFullBreakdown(currentSummary: summary)
                } label: {
                    HStack(spacing: 2) {
                        Text("点按看明细")
                        Image(systemName: "chevron.right")
                            .font(.system(size: 9.5, weight: .semibold))
                    }
                    .panelFont(size: 11.5, weight: .semibold)
                    .foregroundColor(stage.accentPillForeground)
                    .padding(.horizontal, 8)
                    .padding(.vertical, 5)
                    .background(
                        Capsule(style: .continuous)
                            .fill(stage.focalAccent.opacity(stage.isDark ? 0.14 : 0.09))
                    )
                    .overlay(
                        Capsule(style: .continuous)
                            .strokeBorder(stage.focalAccent.opacity(stage.isDark ? 0.30 : 0.22), lineWidth: 0.75)
                    )
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .fixedSize(horizontal: true, vertical: false)
                .accessibilityLabel("查看全部消耗明细")
                .accessibilityHint("点按打开完整消耗汇总与工具、模型明细列表")
            }
            .padding(.top, 4)
            .overlay(alignment: .top) {
                Rectangle().fill(stage.hairline).frame(height: 0.75)
            }
        }
        .padding(.horizontal, 14)
        .padding(.top, 12)
        .padding(.bottom, 6)
        .dinggaoChrome(cornerRadius: 18)
    }

    private func breakdownRowView(row: DinggaoUsageBreakdownRow, maxSharePct: Double) -> some View {
        let color = row.sourceMix == nil ? DinggaoUsagePalette.seriesColor(for: row.family, in: stage) : stage.inkSecondary
        let shape = RoundedRectangle(cornerRadius: 12, style: .continuous)
        let cacheText = row.totals.cacheHitPct.map { "缓存 \(DinggaoUsageFormat.percent($0))" } ?? "无缓存"
        let subLine: String = {
            if let mix = row.sourceMix { return mix }
            if breakdownMode == .tools {
                return "今日 \(DinggaoUsageFormat.tokens(row.todayTokens)) · \(cacheText) · \(row.secondaryCount) 模型"
            }
            let hitSuffix = row.totals.cacheHitPct.map { " (\(DinggaoUsageFormat.percent($0)))" } ?? ""
            return "入 \(DinggaoUsageFormat.tokens(row.totals.input)) · 出 \(DinggaoUsageFormat.tokens(row.totals.output)) · 缓读 \(DinggaoUsageFormat.tokens(row.totals.cacheRead))\(hitSuffix)"
        }()

        return HStack(spacing: 10) {
            ZStack {
                RoundedRectangle(cornerRadius: 8, style: .continuous)
                    .fill(color.opacity(stage.isDark ? 0.14 : 0.10))
                    .overlay(
                        RoundedRectangle(cornerRadius: 8, style: .continuous)
                            .strokeBorder(color.opacity(0.32), lineWidth: 0.8)
                    )
                Image(systemName: row.sourceMix == nil ? row.family.symbolName : "square.stack")
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundColor(color)
            }
            .frame(width: 28, height: 28)
            .accessibilityHidden(true)

            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 6) {
                    if row.isLiveActive {
                        Circle()
                            .fill(stage.focalAccent)
                            .frame(width: 5.5, height: 5.5)
                    }
                    Text(row.name)
                        .panelFont(size: 13.5, weight: .semibold)
                        .foregroundColor(stage.inkPrimary)
                        .lineLimit(1)
                    originCapsule(row.originTag, isCindy: row.isCindyOrigin)
                    Spacer(minLength: 4)
                    HStack(alignment: .firstTextBaseline, spacing: 6) {
                        Text(DinggaoUsageFormat.tokens(row.totals.total))
                            .panelFont(size: 13.5, weight: .bold, design: .monospaced)
                            .monospacedDigit()
                            .foregroundColor(stage.inkPrimary)
                        Text(DinggaoUsageFormat.percent(row.sharePct))
                            .panelFont(size: 11.5, weight: .semibold)
                            .monospacedDigit()
                            .foregroundColor(stage.inkSecondary)
                            .frame(minWidth: 38, alignment: .trailing)
                    }
                }

                HStack(spacing: 8) {
                    Text(subLine)
                        .minimumScaleFactor(0.78)
                        .panelFont(size: 11.5, weight: .medium)
                        .monospacedDigit()
                        .foregroundColor(stage.inkTertiary)
                        .lineLimit(1)
                    Spacer(minLength: 4)
                    GeometryReader { g in
                        let fill = min(1.0, max(0.04, row.sharePct / max(1.0, maxSharePct)))
                        ZStack(alignment: .leading) {
                            Capsule(style: .continuous)
                                .fill(stage.isDark ? Color.white.opacity(0.07) : Color(panelHex: "0F172A").opacity(0.07))
                            Capsule(style: .continuous)
                                .fill(color)
                                .frame(width: max(3, g.size.width * CGFloat(fill)))
                        }
                    }
                    .frame(width: 48, height: 4)
                    .accessibilityHidden(true)
                }
            }

            Image(systemName: "chevron.right")
                .font(.system(size: 11, weight: .semibold))
                .foregroundColor(stage.inkTertiary.opacity(0.75))
                .accessibilityHidden(true)
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 8)
        .frame(minHeight: 56)
        .background(shape.fill(stage.insetSurface))
        .overlay(shape.strokeBorder(stage.hairline, lineWidth: 0.8))
        .contentShape(Rectangle())
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(row.name)，\(row.originTag)\(row.isLiveActive ? "，当前活跃" : "")")
        .accessibilityValue("\(DinggaoUsageFormat.tokens(row.totals.total))，占比 \(DinggaoUsageFormat.percent(row.sharePct))，\(subLine)")
        .accessibilityHint("点按查看输入、输出与缓存详情")
    }

    // MARK: - Shared Small Controls

    private func originCapsule(_ text: String, isCindy: Bool) -> some View {
        let fg = isCindy ? stage.accentPillForeground : DinggaoUsagePalette.externalPillForeground(in: stage)
        let bg = isCindy
            ? stage.focalAccent.opacity(stage.isDark ? 0.14 : 0.09)
            : DinggaoUsagePalette.externalPillBackground(in: stage)
        let bd = isCindy
            ? stage.focalAccent.opacity(stage.isDark ? 0.34 : 0.24)
            : DinggaoUsagePalette.externalPillBorder(in: stage)

        return Text(text)
            .panelFont(size: 10.5, weight: .semibold)
            .foregroundColor(fg)
            .padding(.horizontal, 6)
            .padding(.vertical, 1.5)
            .background(Capsule(style: .continuous).fill(bg))
            .overlay(Capsule(style: .continuous).strokeBorder(bd, lineWidth: 0.75))
            .fixedSize(horizontal: true, vertical: false)
    }

    private func segmentedControl<T: Hashable>(
        items: [T],
        selection: Binding<T>,
        label: @escaping (T) -> String,
        accessibilityName: String,
        slim: Bool = false
    ) -> some View {
        let outerShape = RoundedRectangle(cornerRadius: 10, style: .continuous)
        let innerShape = RoundedRectangle(cornerRadius: 7.5, style: .continuous)
        let segBg = stage.isDark ? stage.insetSurface : Color(panelHex: "E9EDF4")
        let activeBg = stage.isDark ? Color(panelHex: "161D2B") : Color.white
        let activeBd = stage.isDark ? stage.focalAccent.opacity(0.28) : Color(panelHex: "0F172A").opacity(0.08)

        return HStack(spacing: 2) {
            ForEach(items, id: \.self) { item in
                let active = selection.wrappedValue == item
                Button {
                    guard selection.wrappedValue != item else { return }
                    selection.wrappedValue = item
                } label: {
                    Text(label(item))
                        .panelFont(size: slim ? 13 : 14, weight: active ? .semibold : .medium)
                        .foregroundColor(active ? stage.inkPrimary : stage.inkSecondary)
                        .padding(.horizontal, slim ? 10 : 11)
                        .frame(height: slim ? 24 : 26)
                        .background {
                            if active {
                                innerShape.fill(activeBg)
                                    .overlay(innerShape.strokeBorder(activeBd, lineWidth: 0.8))
                                    .shadow(color: .black.opacity(stage.isDark ? 0.18 : 0.06), radius: 2, x: 0, y: 1)
                            }
                        }
                        .frame(minHeight: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("\(accessibilityName)：\(label(item))")
                .accessibilityAddTraits(active ? .isSelected : [])
            }
        }
        .padding(.horizontal, 3)
        .frame(height: slim ? 30 : 34)
        .background(outerShape.fill(segBg))
        .overlay(outerShape.strokeBorder(stage.hairline, lineWidth: 0.85))
    }
}

// MARK: - Progressive Disclosure Sheet 1: Full Breakdown & Tool / Model Detail

private struct AIUsageBreakdownSnapshot {
    let origin: DinggaoUsageOriginFilter
    let range: DinggaoUsageRange
    let initialMode: DinggaoUsageBreakdownMode
    let toolsSummary: DinggaoUsageSummary
    let modelsSummary: DinggaoUsageSummary
}

private struct UsagePriceRows: View {
    let totals: DinggaoUsageTotals
    var body: some View {
        let price = totals.estimate
        InfoRow("标准 API 估值", value: price.label(tokens: totals.total))
        if price.pricedTokens > 0 {
            InfoRow("未缓存输入", value: DinggaoUsageFormat.usd(price.input))
            InfoRow("输出", value: DinggaoUsageFormat.usd(price.output))
            InfoRow("缓存读取", value: DinggaoUsageFormat.usd(price.cacheRead))
            InfoRow("缓存写入", value: DinggaoUsageFormat.usd(price.cacheWrite))
        }
        let unpriced = price.unpricedTokens(in: totals.total)
        if unpriced > 0 {
            InfoRow("未计价 Token", value: DinggaoUsageFormat.tokens(unpriced))
        }
        if !totals.priceDate.isEmpty { InfoRow("Mac 价目表日期", value: totals.priceDate) }
        Text("按 Mac 后台的模型价目表估算。按单次请求判断长上下文，仅有日汇总的部分按基础价估算。未计入订阅、折扣和工具费用。")
            .font(.caption).foregroundStyle(.secondary)
    }
}

private struct AIUsageBreakdownSheet: View {
    let snapshot: AIUsageBreakdownSnapshot

    @State private var mode: DinggaoUsageBreakdownMode
    @Environment(\.dinggaoStage) private var stage
    @Environment(\.dismiss) private var dismiss

    init(snapshot: AIUsageBreakdownSnapshot) {
        self.snapshot = snapshot
        _mode = State(initialValue: snapshot.initialMode)
    }

    private var activeSummary: DinggaoUsageSummary {
        mode == .tools ? snapshot.toolsSummary : snapshot.modelsSummary
    }

    var body: some View {
        let summary = activeSummary
        let rows = summary.breakdownRows

        CompatNavigation {
            List {
                Section("\(snapshot.range.shortPeriodLabel)总览 · \(snapshot.origin.label)") {
                    InfoRow("总 Token", value: DinggaoUsageFormat.tokens(summary.periodTotals.total))
                    InfoRow("有效输入（非缓存）", value: DinggaoUsageFormat.tokens(summary.periodTotals.input))
                    InfoRow("输出 Token", value: DinggaoUsageFormat.tokens(summary.periodTotals.output))
                    InfoRow("缓存读取", value: DinggaoUsageFormat.tokens(summary.periodTotals.cacheRead))
                    InfoRow("缓存写入", value: DinggaoUsageFormat.tokens(summary.periodTotals.cacheWrite))
                    InfoRow(
                        "缓存命中率",
                        value: summary.periodTotals.cacheHitPct.map(DinggaoUsageFormat.percent) ?? "—"
                    )
                    if snapshot.origin == .all {
                        InfoRow(
                            "来源构成",
                            value: "Cindy \(DinggaoUsageFormat.tokens(summary.periodCindy)) · 外部 \(DinggaoUsageFormat.tokens(summary.periodExternal))"
                        )
                    }
                    if snapshot.range != .today {
                        InfoRow("日均消耗", value: DinggaoUsageFormat.tokens(summary.periodDailyAverage))
                    }
                    UsagePriceRows(totals: summary.periodTotals)
                    if summary.periodTotals.costUsd > 0.005 {
                        InfoRow("已记录的 API 成本", value: String(format: "$%.2f", summary.periodTotals.costUsd))
                    }
                }

                Section(mode == .tools ? "按工具明细（\(rows.count)）" : "按模型明细（\(rows.count)）") {
                    Picker("统计维度", selection: $mode) {
                        ForEach(DinggaoUsageBreakdownMode.allCases, id: \.self) { item in
                            Text(item.label).tag(item)
                        }
                    }
                    .pickerStyle(.segmented)

                    if rows.isEmpty {
                        Text("当前筛选条件下暂无消耗记录")
                            .font(.callout)
                            .foregroundStyle(.secondary)
                    } else {
                        ForEach(rows) { row in
                            NavigationLink {
                                AIUsageDetailList(row: row, range: snapshot.range, mode: mode)
                                    .environment(\.dinggaoStage, stage)
                            } label: {
                                breakdownSheetRow(row: row)
                            }
                        }
                    }
                }
            }
            .navigationTitle("消耗明细")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("完成") { dismiss() }
                }
            }
        }
        .compatMediumLargeDetents()
    }

    private func breakdownSheetRow(row: DinggaoUsageBreakdownRow) -> some View {
        let color = row.sourceMix == nil ? DinggaoUsagePalette.seriesColor(for: row.family, in: stage) : stage.inkSecondary
        let cacheText = row.totals.cacheHitPct.map { "缓存 \(DinggaoUsageFormat.percent($0))" } ?? "无缓存"
        let subText: String = {
            if let mix = row.sourceMix { return mix }
            if mode == .tools {
                return "今日 \(DinggaoUsageFormat.tokens(row.todayTokens)) · \(cacheText) · \(row.secondaryCount) 模型"
            }
            return "入 \(DinggaoUsageFormat.tokens(row.totals.input)) · 出 \(DinggaoUsageFormat.tokens(row.totals.output)) · \(cacheText)"
        }()

        return HStack(spacing: 10) {
            ZStack {
                RoundedRectangle(cornerRadius: 7, style: .continuous)
                    .fill(color.opacity(stage.isDark ? 0.16 : 0.10))
                Image(systemName: row.sourceMix == nil ? row.family.symbolName : "square.stack")
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundColor(color)
            }
            .frame(width: 26, height: 26)
            .accessibilityHidden(true)

            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 6) {
                    if row.isLiveActive {
                        Circle()
                            .fill(stage.focalAccent)
                            .frame(width: 6, height: 6)
                    }
                    Text(row.name)
                        .font(.body.weight(.medium))
                        .lineLimit(1)
                    Text(row.originTag)
                        .font(.caption2.weight(.semibold))
                        .foregroundStyle(.secondary)
                }
                Text(subText)
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }

            Spacer(minLength: 8)

            VStack(alignment: .trailing, spacing: 2) {
                Text(DinggaoUsageFormat.tokens(row.totals.total))
                    .font(.body.weight(.semibold).monospacedDigit())
                Text(DinggaoUsageFormat.percent(row.sharePct))
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(.secondary)
            }
        }
        .padding(.vertical, 2)
    }
}

private struct AIUsageDetailSheet: View {
    let row: DinggaoUsageBreakdownRow
    let range: DinggaoUsageRange
    let mode: DinggaoUsageBreakdownMode

    @Environment(\.dinggaoStage) private var stage
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        CompatNavigation {
            AIUsageDetailList(row: row, range: range, mode: mode)
                .environment(\.dinggaoStage, stage)
                .toolbar {
                    ToolbarItem(placement: .confirmationAction) {
                        Button("完成") { dismiss() }
                    }
                }
        }
        .compatMediumLargeDetents()
    }
}

private struct AIUsageDetailList: View {
    let row: DinggaoUsageBreakdownRow
    let range: DinggaoUsageRange
    let mode: DinggaoUsageBreakdownMode

    var body: some View {
        List {
            Section("\(range.shortPeriodLabel)汇总") {
                InfoRow("总 Token", value: DinggaoUsageFormat.tokens(row.totals.total))
                if row.totals.requestCount > 0 {
                    InfoRow("有用量的请求（日志）", value: String(row.totals.requestCount))
                }
                if row.totals.turns > 0 {
                    InfoRow("已记录轮次（Cindy 账本）", value: String(row.totals.turns))
                }
                InfoRow("有效输入（非缓存）", value: DinggaoUsageFormat.tokens(row.totals.input))
                InfoRow("输出 Token", value: DinggaoUsageFormat.tokens(row.totals.output))
                InfoRow("缓存读取", value: DinggaoUsageFormat.tokens(row.totals.cacheRead))
                InfoRow("缓存写入", value: DinggaoUsageFormat.tokens(row.totals.cacheWrite))
                InfoRow(
                    "缓存命中率",
                    value: row.totals.cacheHitPct.map(DinggaoUsageFormat.percent) ?? "—"
                )
                InfoRow("占比", value: DinggaoUsageFormat.percent(row.sharePct))
            }

            if !row.subSplits.isEmpty {
                Section(mode == .models ? "按调用来源拆分（自动去重）" : "按模型拆分") {
                    ForEach(row.subSplits) { sub in
                        HStack(spacing: 8) {
                            VStack(alignment: .leading, spacing: 2) {
                                Text(sub.title)
                                    .font(.body.weight(.medium))
                                let hit = sub.totals.cacheHitPct.map { "缓存 \(DinggaoUsageFormat.percent($0))" } ?? ""
                                Text("入 \(DinggaoUsageFormat.tokens(sub.totals.input)) · 出 \(DinggaoUsageFormat.tokens(sub.totals.output))\(hit.isEmpty ? "" : " · \(hit)")")
                                    .font(.caption.monospacedDigit())
                                    .foregroundStyle(.secondary)
                            }
                            Spacer()
                            VStack(alignment: .trailing, spacing: 2) {
                                Text(DinggaoUsageFormat.tokens(sub.totals.total))
                                    .font(.body.weight(.semibold).monospacedDigit())
                                Text(DinggaoUsageFormat.percent(sub.sharePct))
                                    .font(.caption.monospacedDigit())
                                    .foregroundStyle(.secondary)
                            }
                        }
                        .padding(.vertical, 2)
                    }
                }
            }

            Section("实时与峰值") {
                InfoRow(
                    "当前实时速率",
                    value: row.liveRatePerMin >= 1 ? DinggaoUsageFormat.ratePerMin(row.liveRatePerMin) : "当前闲置"
                )
                InfoRow("今日累计", value: DinggaoUsageFormat.tokens(row.todayTokens))
                if !row.peakDayLabel.isEmpty && row.peakDayTokens > 0 {
                    InfoRow(
                        "单日峰值",
                        value: "\(DinggaoUsageFormat.tokens(row.peakDayTokens)) (\(row.peakDayLabel))"
                    )
                }
                UsagePriceRows(totals: row.totals)
                if row.totals.costUsd > 0.005 {
                    InfoRow("已记录的 API 成本", value: String(format: "$%.2f", row.totals.costUsd))
                }
            }
        }
        .navigationTitle("\(row.name) · \(row.originTag)")
        .navigationBarTitleDisplayMode(.inline)
    }
}

// MARK: - Progressive Disclosure Sheet 2: Data Sources Transparency Sheet

private struct AIUsageSourcesSheet: View {
    let sources: [DinggaoUsageSourceInfo]
    let updatedAtMs: Double?
    let timings: [UsageResizeSample]

    @Environment(\.dismiss) private var dismiss

    var body: some View {
        CompatNavigation {
            List {
                if !timings.isEmpty {
                    Section {
                        ForEach([true, false], id: \.self) { expanded in
                            let samples = timings.filter { $0.expanded == expanded }
                            if let last = samples.last {
                                InfoRow(expanded ? "最近展开" : "最近收起",
                                        value: String(format: "布局 %.1f ms · 总计 %.1f ms", last.layout, last.total))
                            }
                        }
                        InfoRow("最近 \(timings.count) 次中最慢", value: String(format: "%.1f ms", timings.map(\.total).max() ?? 0))
                    } header: {
                        Text("明细伸缩耗时 · 本机")
                    } footer: {
                        Text("从按钮触发开始，布局计到列表高度更新，总计到随后主线程首次空闲。均不含屏幕显示时间。仅在本页内存中保留最近 20 次，不上传。")
                    }
                }

                Section("本机扫描数据源（Mac）") {
                    ForEach(sources) { src in
                        HStack(spacing: 10) {
                            VStack(alignment: .leading, spacing: 3) {
                                Text(src.name)
                                    .font(.body.weight(.medium))
                                let detail: String = {
                                    if src.id == "cindy" {
                                        if src.sessionsCount > 0 || src.recordsCount > 0 {
                                            return "\(src.note) · \(src.sessionsCount) 份账本 / \(src.recordsCount) 条日记录"
                                        }
                                        return src.note
                                    }
                                    return src.sessionsCount > 0
                                        ? "\(src.note) · \(src.sessionsCount) 个会话"
                                        : src.note
                                }()
                                Text(detail)
                                    .font(.caption)
                                    .foregroundStyle(.secondary)
                            }
                            Spacer()
                            Label(
                                src.isSynced ? "已同步" : "暂无日志",
                                systemImage: src.isSynced ? "checkmark.circle.fill" : "clock"
                            )
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(src.isSynced ? Color.green : Color.secondary)
                        }
                        .padding(.vertical, 2)
                    }
                }

                Section("实时流与隐私边界") {
                    Label(
                        "实时消耗速率、60 分钟脉冲曲线、活跃会话与最紧额度直接复用 Mac 本地 2s 增量流，空闲时 0% 后台轮询。",
                        systemImage: "waveform.path.ecg"
                    )
                    .font(.footnote)
                    .foregroundStyle(.secondary)

                    Label(
                        "仅在 Mac 本地增量解析 Token 计数、模型名与时间戳，绝不读取或发送任何对话正文至 iPad。纯浏览器网页聊天无本地日志，暂不纳入自动统计。",
                        systemImage: "hand.raised.fill"
                    )
                    .font(.footnote)
                    .foregroundStyle(.secondary)

                    if let ms = updatedAtMs, ms > 0 {
                        InfoRow(
                            "最近同步",
                            value: Date(timeIntervalSince1970: ms / 1000.0)
                                .formatted(date: .omitted, time: .standard)
                        )
                    }
                }
            }
            .navigationTitle("本机 AI 数据源")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("完成") { dismiss() }
                }
            }
        }
        .compatMediumLargeDetents()
    }
}

private extension AIUsageCard {
    func dashboardBars(_ summary: DinggaoUsageSummary, selection: Binding<Int?>) -> some View {
        VStack(spacing: 2) {
            HStack(spacing: 10) {
                Text(summary.isHourlyBars ? "今日分时消耗" : "每日 Token 消耗")
                    .font(.system(size: 16, weight: .semibold)).foregroundColor(stage.inkPrimary)
                if summary.unallocatedToday > 0 && selection.wrappedValue == nil {
                    Text("未分时 " + DinggaoUsageFormat.tokens(summary.unallocatedToday))
                        .accessibilityHint("日账本中没有对应时间戳的部分已计入今日总量。")
                }
                Spacer(minLength: 2)
                if let index = selection.wrappedValue, summary.barColumns.indices.contains(index) {
                    let column = summary.barColumns[index]
                    Text("\(column.fullLabel) · \(DinggaoUsageFormat.tokens(column.total)) · \(column.topSummary)")
                        .foregroundColor(stage.accentPillForeground)
                } else {
                    ForEach(summary.familyShares, id: \.family) { share in
                        HStack(spacing: 4) {
                            Circle().fill(DinggaoUsagePalette.seriesColor(for: share.family, in: stage))
                                .frame(width: 8, height: 8)
                            Text(share.family.legendTitle)
                        }
                    }
                }
            }
            .lineLimit(1).minimumScaleFactor(0.8).font(.system(size: 13, weight: .medium))
            .foregroundColor(stage.inkSecondary)
            DinggaoUsageStackedBarChart(columns: summary.barColumns, ceiling: summary.barCeiling,
                                        isHourly: summary.isHourlyBars, scrubbedIndex: selection)
        }
        .padding(.horizontal, 13).padding(.vertical, 8)
        .background { Color.clear.dinggaoChrome(cornerRadius: 16) }
    }

    func dashboardBreakdown(_ summary: DinggaoUsageSummary) -> some View {
        VStack(spacing: 6) {
            HStack {
                Text("消耗构成").font(.system(size: 16, weight: .semibold)).foregroundColor(stage.inkPrimary)
                Button { openFullBreakdown(currentSummary: summary) } label: {
                    Image(systemName: "arrow.up.left.and.arrow.down.right").foregroundColor(stage.accentPillForeground)
                }.accessibilityLabel("全部消耗明细")
                Spacer(minLength: 0)
                segmentedControl(items: DinggaoUsageBreakdownMode.allCases, selection: $breakdownMode,
                                 label: \.label, accessibilityName: "统计维度", slim: true)
            }
            GeometryReader { geo in
                HStack(spacing: 2) {
                    ForEach(summary.familyShares, id: \.family) { part in
                        let width = geo.size.width - CGFloat(max(0, summary.familyShares.count - 1)) * 2
                        RoundedRectangle(cornerRadius: 2)
                            .fill(DinggaoUsagePalette.seriesColor(for: part.family, in: stage))
                            .frame(width: max(0, width * CGFloat(part.sharePct / 100)))
                    }
                }
            }.frame(height: 8)
            subagentUsage(summary)
            breakdownLine(nil)
            if summary.breakdownRows.isEmpty {
                CardEmpty("暂无消耗记录", "tray").frame(maxHeight: .infinity)
            } else {
                ScrollView {
                    let rows = ForEach(summary.breakdownRows) { row in
                        Button { activeSheet = .rowDetail(row, timeRange, breakdownMode) } label: {
                            breakdownLine(row).frame(height: 34).contentShape(Rectangle())
                                .overlay(alignment: .top) { Rectangle().fill(stage.hairline).frame(height: 1) }
                        }.buttonStyle(.plain)
                    }
                    // Keep short summaries mounted when the scroll viewport shrinks.
                    if summary.breakdownRows.count <= 12 {
                        VStack(spacing: 0) { rows }
                    } else {
                        LazyVStack(spacing: 0) { rows }
                    }
                }
            }
        }
        .padding(.horizontal, 13).padding(.vertical, 9)
        .background { Color.clear.dinggaoChrome(cornerRadius: 16) }
    }

    func breakdownLine(_ row: DinggaoUsageBreakdownRow?) -> some View {
        HStack(spacing: 4) {
            if let row {
                if let mix = row.sourceMix {
                    VStack(alignment: .leading, spacing: 0) {
                        Text(row.name)
                        Text(mix).font(.system(size: 11)).foregroundColor(stage.inkSecondary)
                    }
                } else {
                    Circle().fill(DinggaoUsagePalette.seriesColor(for: row.family, in: stage))
                        .frame(width: 8, height: 8)
                    Text(row.name)
                }
                if row.sourceMix == nil && !row.originTag.isEmpty {
                    Text(row.originTag).font(.system(size: 11)).foregroundColor(stage.inkSecondary)
                }
            } else { Text(breakdownMode == .tools ? "工具" : "模型") }
            Spacer(minLength: 0)
            VStack(alignment: .trailing, spacing: 0) {
                Text(row.map { DinggaoUsageFormat.tokens($0.totals.total) } ?? timeRange.shortPeriodLabel)
                if let row {
                    Text(row.totals.estimate.label(tokens: row.totals.total))
                        .font(.system(size: 11)).foregroundColor(stage.inkSecondary)
                }
            }.frame(width: 82, alignment: .trailing)
            Text(row.map { DinggaoUsageFormat.percent($0.sharePct) } ?? "占比")
                .frame(width: 52, alignment: .trailing)
            Text(row.map { $0.totals.cacheHitPct.map(DinggaoUsageFormat.percent) ?? "—" } ?? "命中率")
                .frame(width: 58, alignment: .trailing)
                .foregroundColor(row?.totals.cacheHitPct == nil ? stage.inkSecondary : DinggaoUsagePalette.okForeground(in: stage))
        }
        .font(.system(size: row == nil ? 13 : 14, weight: .medium)).monospacedDigit()
        .lineLimit(1).minimumScaleFactor(0.8)
        .foregroundColor(row == nil ? stage.inkSecondary : stage.inkPrimary)
    }
}

// Keep high-frequency drag state inside the chart rather than invalidating the table and KPIs.
private struct UsageInspector<Value, Content: View>: View {
    @State private var selection: Value?
    let reset: DinggaoUsageRange
    let origin: DinggaoUsageOriginFilter
    let content: (Binding<Value?>) -> Content
    var body: some View {
        // iPadOS 15 can create a cached IDView without a subgraph during page changes.
        // Keep chart identity stable and reset only the transient inspection state.
        content($selection)
            .onChange(of: reset) { _ in selection = nil }
            .onChange(of: origin) { _ in selection = nil }
    }
}

// Only the layout and disclosure button observe expansion. Pass already-built
// children through so resizing can't invalidate the feed, KPI or chart content.
private struct UsageLandscapeDetail<Bars: View, Heatmap: View, Breakdown: View, Table: View>: View {
    let size: CGSize
    @ObservedObject var expansion: UsageExpansion
    let bars: Bars
    let heatmap: Heatmap
    let breakdown: Breakdown
    let table: Table

    var body: some View {
        let normal = UsageDashboardLayout(height: size.height, expanded: false)
        let open = UsageDashboardLayout(height: size.height, expanded: true)
        let expanded = expansion.isExpanded
        let layout = expanded ? open : normal
        let gap = layout.gap
        let leftWidth = max(360, ((size.width - gap) * 0.58).rounded())
        let barHeight = normal.chartsHeight - normal.heatmapHeight - gap
        let tableY = layout.chartsHeight + gap
        GeometryReader { geo in
            ZStack(alignment: .topLeading) {
                bars.frame(width: leftWidth, height: barHeight)
                // Both grid geometries are stable. Only the visible one receives touches.
                heatmap.frame(width: leftWidth, height: normal.heatmapHeight)
                    .offset(y: barHeight + gap)
                    .visibleHeatmap(!expanded)
                heatmap.frame(width: leftWidth, height: open.heatmapHeight)
                    .offset(y: barHeight + gap)
                    .visibleHeatmap(expanded)
                breakdown.frame(width: size.width - leftWidth - gap, height: layout.chartsHeight)
                    .offset(x: leftWidth + gap)
                table.frame(width: size.width, height: max(1, geo.size.height - tableY))
                    .offset(y: tableY)
            }
            .frame(width: size.width, height: geo.size.height, alignment: .topLeading)
        }
    }
}

private struct RequestHeight: ViewModifier {
    @ObservedObject var expansion: UsageExpansion
    let normal: CGFloat

    func body(content: Content) -> some View {
        content.frame(height: normal + (expansion.isExpanded ? 160 : 0))
    }
}
