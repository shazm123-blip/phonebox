import PhoneBoxKit
import SwiftUI

// MARK: - Dinggao PR Approval Status Pill Card Primitives (Page 3 Right `github` Card)

/// Architectural header for `github` card, paired symmetrically with `DinggaoSessionsHeader`.
struct DinggaoGitHubHeader: View {
    let username: String
    let notifications: Int?

    @Environment(\.dinggaoStage) private var stage

    var body: some View {
        HStack(spacing: 8) {
            HStack(spacing: 6) {
                Image(systemName: "arrow.triangle.branch")
                    .font(.system(size: 11.5, weight: .semibold))
                    .foregroundColor(stage.focalAccent)
                Text("GitHub")
                    .font(.system(size: 12.5, weight: .semibold))
                    .tracking(0.4)
                    .foregroundColor(stage.inkSecondary)
            }

            if !username.isEmpty {
                Text("@\(username)")
                    .font(.system(size: 11.5, weight: .medium, design: .monospaced))
                    .foregroundColor(stage.inkTertiary)
                    .lineLimit(1)
                    .minimumScaleFactor(0.8)
            }

            Spacer(minLength: 4)

            if let count = notifications {
                let unread = count > 0
                HStack(spacing: 4) {
                    Image(systemName: unread ? "bell.badge.fill" : "bell")
                        .font(.system(size: 10.5, weight: .semibold))
                    Text("\(count)")
                        .font(.system(size: 11, weight: .semibold, design: .monospaced))
                        .monospacedDigit()
                }
                .foregroundColor(unread ? stage.focalAccent : stage.inkSecondary)
                .padding(.horizontal, 8)
                .padding(.vertical, 3)
                .background(
                    Capsule(style: .continuous)
                        .fill(
                            unread
                                ? stage.focalAccent.opacity(stage.isDark ? 0.14 : 0.10)
                                : stage.insetSurface
                        )
                )
                .overlay(
                    Capsule(style: .continuous)
                        .strokeBorder(
                            unread ? stage.focalAccent.opacity(0.30) : stage.hairline,
                            lineWidth: 0.75
                        )
                )
                .accessibilityElement(children: .ignore)
                .accessibilityLabel("GitHub 通知 \(count) 条")
            }
        }
    }
}

/// Architectural section divider header (`待审查请求`, `我的拉取请求`, `通知`) matching `AI 会话`.
struct DinggaoGitHubSectionHeader: View {
    let title: String
    let count: Int
    let highlightWhenNonEmpty: Bool

    @Environment(\.dinggaoStage) private var stage

    var body: some View {
        HStack(spacing: 8) {
            Text(title)
                .font(.system(size: 11, weight: .semibold))
                .tracking(0.45)
                .foregroundColor(stage.inkSecondary)

            Text("\(count)")
                .font(.system(size: 10.5, weight: .semibold, design: .monospaced))
                .monospacedDigit()
                .foregroundColor(
                    (highlightWhenNonEmpty && count > 0) ? stage.focalAccent : stage.inkTertiary
                )
                .padding(.horizontal, 6)
                .padding(.vertical, 1.5)
                .background(
                    Capsule(style: .continuous)
                        .fill(
                            (highlightWhenNonEmpty && count > 0)
                                ? stage.focalAccent.opacity(stage.isDark ? 0.14 : 0.10)
                                : stage.insetSurface
                        )
                )

            Rectangle()
                .fill(stage.hairline)
                .frame(height: 0.75)
        }
    }
}

/// Recessed clean empty placeholder row for a zero-count GitHub section.
struct DinggaoGitHubEmptyRow: View {
    let text: String
    @Environment(\.dinggaoStage) private var stage

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 12, style: .continuous)
        HStack(spacing: 8) {
            Image(systemName: "checkmark.circle")
                .font(.system(size: 12, weight: .medium))
                .foregroundColor(stage.inkTertiary)
            Text(text)
                .font(.system(size: 12, weight: .medium))
                .foregroundColor(stage.inkTertiary)
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 12)
        .frame(minHeight: 40)
        .background(shape.fill(stage.insetSurface.opacity(0.65)))
        .overlay(shape.strokeBorder(stage.hairline.opacity(0.75), lineWidth: 0.7))
    }
}

/// Dinggao `PR Approval Status Pill` card row for Pull Requests, Issues, and Notifications.
/// Guarantees `>= 58 pt` compliant touch height, circular author monogram / PR icon,
/// localized CI & review badges with explicit SF Symbols, and safe external `github.com` link.
struct DinggaoGitHubPRRow: View {
    let item: Value
    let updatedText: String
    let emphasizesReview: Bool

    @Environment(\.dinggaoStage) private var stage

    private var repo: String { item["repo"].string }
    private var number: Int { item["number"].int() }
    private var itemType: String { item["type"].string }
    private var isDraft: Bool { item["draft"].bool() }
    private var author: String { item["author"].string }
    private var ci: DinggaoGitHubCI { DinggaoGitHubCI(raw: item["ci"].string) }
    private var review: DinggaoGitHubReview { DinggaoGitHubReview(raw: item["review"].string) }
    private var reason: String { item["reason"].string }

    private var linkURL: URL? {
        DinggaoGitHubFormat.safeURL(repo: repo, type: itemType, number: number)
    }

    private var isAttentionState: Bool {
        ci == .failed || review == .changesRequested
    }

    private var rowAccent: Color {
        if isAttentionState { return stage.danger }
        if emphasizesReview || review == .pending || review == .approved { return stage.focalAccent }
        return stage.inkSecondary
    }

    private var metadataLine: String {
        [
            repo,
            number > 0 ? "#\(number)" : "",
            author.isEmpty ? "" : "@\(author)",
            updatedText,
        ]
        .filter { !$0.isEmpty }
        .joined(separator: " · ")
    }

    private var displayTitle: String {
        item["title"].string.or("未命名请求")
    }

    var body: some View {
        let card = rowContent
        if let url = linkURL {
            Link(destination: url) {
                card
            }
            .buttonStyle(.plain)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(displayTitle)
            .accessibilityValue(accessibilitySummary)
            .accessibilityAddTraits(.isLink)
            .accessibilityHint("在浏览器中打开 GitHub")
        } else {
            card
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(displayTitle)
                .accessibilityValue(accessibilitySummary)
        }
    }

    private var rowContent: some View {
        let shape = RoundedRectangle(cornerRadius: 14, style: .continuous)
        let elevated = emphasizesReview || isAttentionState

        return HStack(alignment: .top, spacing: 10) {
            // Left: Circular monogram avatar (PR Approval Status Pill signature) or Issue/PR glyph
            avatarBadge
                .padding(.top, 2)

            // Center: Title + Metadata + Localized CI & Review Status Pills
            VStack(alignment: .leading, spacing: 5) {
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    if isDraft {
                        Text("草稿")
                            .font(.system(size: 10.5, weight: .semibold))
                            .foregroundColor(stage.inkSecondary)
                            .lineLimit(1)
                            .fixedSize(horizontal: true, vertical: false)
                            .padding(.horizontal, 5.5)
                            .padding(.vertical, 1.5)
                            .background(Capsule(style: .continuous).fill(stage.surface))
                            .overlay(Capsule(style: .continuous).strokeBorder(stage.hairline, lineWidth: 0.7))
                    }

                    Text(displayTitle)
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundColor(stage.inkPrimary)
                        .lineLimit(2)
                        .multilineTextAlignment(.leading)
                }

                if !metadataLine.isEmpty {
                    Text(metadataLine)
                        .font(.system(size: 11, weight: .regular, design: .monospaced))
                        .monospacedDigit()
                        .foregroundColor(stage.inkSecondary)
                        .lineLimit(1)
                        .minimumScaleFactor(0.8)
                }

                if ci != .none || review != .none || !reason.isEmpty {
                    HStack(spacing: 6) {
                        if ci != .none {
                            badgePill(
                                text: ci.chineseLabel,
                                symbol: ci.symbolName,
                                color: ciColor
                            )
                        }
                        if review != .none {
                            badgePill(
                                text: review.chineseLabel,
                                symbol: review.symbolName,
                                color: reviewColor
                            )
                        }
                        if !reason.isEmpty && ci == .none && review == .none {
                            badgePill(
                                text: reason,
                                symbol: "bell.fill",
                                color: stage.focalAccent
                            )
                        }
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)

            if linkURL != nil {
                Image(systemName: "arrow.up.right")
                    .font(.system(size: 10.5, weight: .semibold))
                    .foregroundColor(stage.inkTertiary)
                    .padding(.top, 4)
                    .accessibilityHidden(true)
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
        .frame(minHeight: 58, alignment: .topLeading)
        .background(
            shape.fill(
                elevated
                    ? (stage.isDark ? stage.elevatedSurface : stage.surface)
                    : stage.insetSurface
            )
        )
        .overlay(
            shape.strokeBorder(
                isAttentionState
                    ? stage.danger.opacity(stage.isDark ? 0.42 : 0.30)
                    : (elevated ? rowAccent.opacity(stage.isDark ? 0.30 : 0.22) : stage.hairline),
                lineWidth: elevated ? 0.9 : 0.75
            )
        )
        .shadow(
            color: (elevated && !stage.isDark && !stage.noShadows)
                ? Color(panelHex: "0F172A").opacity(0.045)
                : .clear,
            radius: 7, x: 0, y: 2
        )
        .contentShape(shape)
    }

    private var avatarBadge: some View {
        ZStack {
            Circle()
                .fill(rowAccent.opacity(stage.isDark ? 0.14 : 0.10))
                .overlay(
                    Circle()
                        .strokeBorder(rowAccent.opacity(stage.isDark ? 0.38 : 0.26), lineWidth: 0.85)
                )

            if let initials = DinggaoGitHubFormat.initials(for: author) {
                Text(initials)
                    .font(.system(size: 11, weight: .bold, design: .monospaced))
                    .foregroundColor(rowAccent)
            } else {
                Image(systemName: itemType == "Issue" ? "smallcircle.filled.circle" : "arrow.triangle.pull")
                    .font(.system(size: 11.5, weight: .semibold))
                    .foregroundColor(rowAccent)
            }
        }
        .frame(width: 30, height: 30)
    }

    private var ciColor: Color {
        switch ci {
        case .passed: return stage.focalAccent
        case .failed: return stage.danger
        case .pending: return stage.isDark ? Color(panelHex: "F59E0B") : Color(panelHex: "B45309")
        case .none: return stage.inkSecondary
        }
    }

    private var reviewColor: Color {
        switch review {
        case .approved: return stage.focalAccent
        case .changesRequested: return stage.danger
        case .pending: return stage.inkSecondary
        case .none: return stage.inkSecondary
        }
    }

    private func badgePill(text: String, symbol: String, color: Color) -> some View {
        HStack(spacing: 3.5) {
            Image(systemName: symbol)
                .font(.system(size: 9.5, weight: .semibold))
            Text(text)
                .font(.system(size: 11, weight: .semibold))
        }
        .foregroundColor(color)
        .padding(.horizontal, 6.5)
        .padding(.vertical, 2)
        .background(
            Capsule(style: .continuous)
                .fill(color.opacity(stage.isDark ? 0.15 : 0.095))
        )
        .overlay(
            Capsule(style: .continuous)
                .strokeBorder(color.opacity(stage.isDark ? 0.32 : 0.22), lineWidth: 0.7)
        )
        .lineLimit(1)
    }

    private var accessibilitySummary: String {
        var parts: [String] = []
        if isDraft { parts.append("草稿") }
        if !metadataLine.isEmpty { parts.append(metadataLine) }
        if ci != .none { parts.append(ci.chineseLabel) }
        if review != .none { parts.append(review.chineseLabel) }
        if !reason.isEmpty && ci == .none && review == .none { parts.append(reason) }
        return parts.joined(separator: "，")
    }
}
