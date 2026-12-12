import Foundation

/// Normalized semantic status for AI coding sessions on Page 3 (`work` / `sessions`).
/// Every state maps to an explicit Chinese label, sort priority, shimmer eligibility,
/// and monochrome SF Symbol so states never rely on color alone (`accessibility.md`, `color.md`).
public enum DinggaoSessionStatus: String, Equatable, Sendable {
    case waiting
    case failed
    case busy
    case shell
    case completed
    case stopped
    case idle
    case unknown

    public init(rawStatus: String) {
        let s = rawStatus.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        self = DinggaoSessionStatus(rawValue: s) ?? .unknown
    }

    /// Priority ordering matching desktop panel (urgent waiting/failed first, then busy/shell, then idle).
    public var sortRank: Int {
        switch self {
        case .waiting: return 0
        case .failed: return 1
        case .busy: return 2
        case .shell: return 3
        case .completed: return 4
        case .stopped: return 5
        case .idle: return 6
        case .unknown: return 7
        }
    }

    /// Whether this session deserves elevated active shimmer presentation (`AI Thinking Shimmer Pill`).
    public var isActive: Bool {
        switch self {
        case .waiting, .failed, .busy, .shell: return true
        case .completed, .stopped, .idle, .unknown: return false
        }
    }

    /// Whether GPU-composited optical light shimmer sweep should run (only live working/waiting states).
    public var usesOpticalShimmer: Bool {
        switch self {
        case .busy, .shell, .waiting: return true
        default: return false
        }
    }

    /// Semantic alert category (sole focal Ice-Blue/Cobalt for work; semantic Crimson/Amber for attention).
    public var tone: DinggaoSessionTone {
        switch self {
        case .waiting, .failed: return .danger
        case .busy, .shell: return .focal
        case .completed, .stopped, .idle, .unknown: return .neutral
        }
    }

    public var chineseLabel: String {
        switch self {
        case .waiting: return "等待审批"
        case .failed: return "执行失败"
        case .busy: return "思考中"
        case .shell: return "命令执行"
        case .completed: return "已完成"
        case .stopped: return "已停止"
        case .idle: return "空闲"
        case .unknown: return "未知"
        }
    }

    public var symbolName: String {
        switch self {
        case .waiting: return "exclamationmark.bubble.fill"
        case .failed: return "exclamationmark.triangle.fill"
        case .busy: return "waveform.path.ecg"
        case .shell: return "terminal.fill"
        case .completed: return "checkmark.circle"
        case .stopped: return "stop.circle"
        case .idle: return "moon"
        case .unknown: return "circle"
        }
    }
}

public enum DinggaoSessionTone: Equatable, Sendable {
    case focal
    case danger
    case neutral
}

/// Pure formatting & localization utilities for `sessions` rows and `SessionDetail`.
public enum DinggaoSessionFormat {
    /// Formats elapsed session age cleanly in Chinese (`"现在"`, `"12 分"`, `"1 小时 20 分"`, `"2 天 3 小时"`).
    public static func elapsedLabel(sinceMs: Double?, now: Date = Date()) -> String? {
        guard let sinceMs, sinceMs.isFinite, sinceMs > 0 else { return nil }
        let deltaMinutes = (now.timeIntervalSince1970 - sinceMs / 1000.0) / 60.0
        guard deltaMinutes.isFinite else { return nil }
        let clampedMinutes = min(max(0.0, deltaMinutes), Double(Int.max / 2))
        let minutes = Int(clampedMinutes)
        if minutes == 0 { return "现在" }
        if minutes < 60 { return "\(minutes) 分" }
        if minutes < 1440 {
            let h = minutes / 60
            let m = minutes % 60
            return m > 0 ? "\(h) 时 \(m) 分" : "\(h) 小时"
        }
        let d = minutes / 1440
        let h = (minutes / 60) % 24
        return h > 0 ? "\(d) 天 \(h) 时" : "\(d) 天"
    }

    /// Computes normalized context window fill `[0, 1]` when both fields are valid.
    public static func contextFill(lastInputTokens: Double?, contextWindow: Double?) -> Double? {
        guard let input = lastInputTokens, let win = contextWindow, input.isFinite, win.isFinite, win > 0, input >= 0 else { return nil }
        return min(1.0, max(0.0, input / win))
    }

    /// Maps raw session JSON metadata keys to clean Chinese display labels for `SessionDetail`.
    public static func fieldLabel(for key: String) -> String {
        switch key {
        case "tool": return "工具"
        case "project": return "项目"
        case "model": return "模型"
        case "effort": return "推理强度"
        case "status": return "状态"
        case "totalTokens": return "总 Token"
        case "inputTokens": return "输入 Token"
        case "cachedInputTokens": return "缓存命中"
        case "outputTokens": return "输出 Token"
        case "reasoningTokens": return "推理 Token"
        case "contextWindow": return "上下文上限"
        case "lastTool": return "最近调用"
        case "waitingFor": return "等待事项"
        case "outcome": return "执行结果"
        default: return key
        }
    }

    /// Formats a detail field value neatly (localizing `status` and compacting token counts).
    public static func formatFieldValue(key: String, rawString: String, numericValue: Double?) -> String {
        switch key {
        case "status":
            return DinggaoSessionStatus(rawStatus: rawString).chineseLabel
        case "totalTokens", "inputTokens", "cachedInputTokens", "outputTokens", "reasoningTokens", "contextWindow":
            if let num = numericValue {
                return DinggaoQuotaFormat.tokens(num)
            }
            return rawString
        case "outcome":
            switch rawString.lowercased() {
            case "completed": return "已完成"
            case "failed": return "失败"
            case "cancelled", "canceled": return "已取消"
            default: return rawString
            }
        default:
            return rawString
        }
    }
}
