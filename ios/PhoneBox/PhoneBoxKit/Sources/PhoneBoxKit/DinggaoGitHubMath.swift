import Foundation

/// Normalized GitHub CI check status with explicit Chinese label and SF Symbol (`color.md`).
public enum DinggaoGitHubCI: Equatable, Sendable {
    case passed
    case failed
    case pending
    case none

    public init(raw: String) {
        switch raw.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() {
        case "pass", "passed", "success", "passing", "ok":
            self = .passed
        case "fail", "failed", "failure", "error", "timed_out":
            self = .failed
        case "pending", "running", "queued", "in_progress", "expected":
            self = .pending
        default:
            self = .none
        }
    }

    public var chineseLabel: String {
        switch self {
        case .passed: return "CI 通过"
        case .failed: return "CI 失败"
        case .pending: return "CI 运行中"
        case .none: return ""
        }
    }

    public var symbolName: String {
        switch self {
        case .passed: return "checkmark.circle.fill"
        case .failed: return "xmark.circle.fill"
        case .pending: return "clock.fill"
        case .none: return ""
        }
    }
}

/// Normalized GitHub review decision with explicit Chinese label and SF Symbol.
public enum DinggaoGitHubReview: Equatable, Sendable {
    case approved
    case changesRequested
    case pending
    case none

    public init(raw: String) {
        switch raw.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() {
        case "approved", "approve":
            self = .approved
        case "changes_requested", "changes", "rejected":
            self = .changesRequested
        case "review_required", "pending", "requested":
            self = .pending
        default:
            self = .none
        }
    }

    public var chineseLabel: String {
        switch self {
        case .approved: return "已批准"
        case .changesRequested: return "需修改"
        case .pending: return "待审查"
        case .none: return ""
        }
    }

    public var symbolName: String {
        switch self {
        case .approved: return "checkmark.seal.fill"
        case .changesRequested: return "exclamationmark.triangle.fill"
        case .pending: return "eye.fill"
        case .none: return ""
        }
    }
}

/// Pure formatting and URL validation helpers for Page 3 `github` PR / Issue rows.
public enum DinggaoGitHubFormat {
    /// Extracts crisp 2-character uppercase initials for `PR Approval Status Pill` author avatars.
    public static func initials(for author: String) -> String? {
        let trimmed = author.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return nil }
        let clean = trimmed.hasPrefix("@") ? String(trimmed.dropFirst()) : trimmed
        let tokens = clean.split { !$0.isLetter && !$0.isNumber }.filter { !$0.isEmpty }
        if tokens.count >= 2, let a = tokens[0].first, let b = tokens[1].first {
            return String([a, b]).uppercased()
        }
        let alnum = clean.filter { $0.isLetter || $0.isNumber }
        guard !alnum.isEmpty else { return nil }
        return String(alnum.prefix(2)).uppercased()
    }

    /// Validates and constructs an external `https://github.com/...` URL strictly on `github.com`.
    public static func safeURL(repo: String, type: String, number: Int) -> URL? {
        guard number > 0, ["", "PullRequest", "Issue"].contains(type) else { return nil }
        let parts = repo.split(separator: "/", omittingEmptySubsequences: false)
        guard parts.count == 2 else { return nil }
        let owner = String(parts[0])
        let name = String(parts[1])
        guard isValidOwner(owner), isValidRepoName(name) else { return nil }
        let path = type == "Issue" ? "issues" : "pull"
        var components = URLComponents()
        components.scheme = "https"
        components.host = "github.com"
        components.path = "/\(owner)/\(name)/\(path)/\(number)"
        guard let url = components.url, url.host == "github.com" else { return nil }
        return url
    }

    private static func isValidOwner(_ owner: String) -> Bool {
        let bytes = Array(owner.utf8)
        guard !bytes.isEmpty, bytes.count <= 39 else { return false }
        guard isASCIIAlphaNum(bytes[0]), isASCIIAlphaNum(bytes[bytes.count - 1]) else { return false }
        for b in bytes {
            if !(isASCIIAlphaNum(b) || b == 0x2D) { return false }
        }
        return true
    }

    private static func isValidRepoName(_ name: String) -> Bool {
        let bytes = Array(name.utf8)
        guard !bytes.isEmpty, bytes.count <= 100, name != ".", name != ".." else { return false }
        for b in bytes {
            if !(isASCIIAlphaNum(b) || b == 0x2D || b == 0x2E || b == 0x5F) { return false }
        }
        return true
    }

    private static func isASCIIAlphaNum(_ b: UInt8) -> Bool {
        (b >= 0x30 && b <= 0x39) || (b >= 0x41 && b <= 0x5A) || (b >= 0x61 && b <= 0x7A)
    }
}
