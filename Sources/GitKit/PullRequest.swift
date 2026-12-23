import Foundation

public struct PullRequest: Equatable {
    public var number: Int, title: String, state: String, url: String, isDraft: Bool, base: String, review: String
    public var passed = 0, failed = 0, pending = 0

    static func parse(_ data: Data) -> PullRequest? {
        guard let j = try? JSONSerialization.jsonObject(with: data) as? [String: Any], let n = j["number"] as? Int else { return nil }
        var pr = PullRequest(number: n, title: j["title"] as? String ?? "", state: j["state"] as? String ?? "", url: j["url"] as? String ?? "",
                             isDraft: j["isDraft"] as? Bool ?? false, base: j["baseRefName"] as? String ?? "", review: j["reviewDecision"] as? String ?? "")
        for c in j["statusCheckRollup"] as? [[String: Any]] ?? [] {
            // CheckRun usa status/conclusion; StatusContext usa state.
            let r = (c["conclusion"] as? String).flatMap { $0.isEmpty ? nil : $0 } ?? c["state"] as? String ?? "PENDING"
            switch r {
            case "SUCCESS", "NEUTRAL", "SKIPPED": pr.passed += 1
            case "PENDING", "EXPECTED", "QUEUED", "IN_PROGRESS": pr.pending += 1
            default: pr.failed += 1
            }
        }
        return pr
    }
}

public struct RemoteHost: Equatable {
    public var host: String, path: String

    /// Entiende https://, ssh:// y git@host:ruta. Descarta credenciales.
    public init?(_ url: String) {
        var h: String, p: String
        if url.contains("://") {
            guard let u = URLComponents(string: url), let host = u.host, ["http", "https", "ssh", "git"].contains(u.scheme ?? "") else { return nil }
            h = host; p = u.path
        } else {
            guard let c = url.firstIndex(of: ":"), !url[..<c].contains("/") else { return nil }
            h = String(url[..<c].split(separator: "@").last ?? ""); p = String(url[url.index(after: c)...])
        }
        p = p.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        if p.hasSuffix(".git") { p.removeLast(4) }
        guard !h.isEmpty, p.contains("/") else { return nil }
        host = h; path = p
    }
    public var isGitHub: Bool { host == "github.com" || host.hasPrefix("github.") }

    /// Página web para crear la PR/MR.
    public func newRequestURL(branch: String, base: String) -> URL? {
        func q(_ s: String) -> String { s.addingPercentEncoding(withAllowedCharacters: .alphanumerics.union(CharacterSet(charactersIn: "-._~/"))) ?? s }
        let root = "https://\(host)/\(path)"
        if isGitHub { return URL(string: "\(root)/compare/\(q(base))...\(q(branch))?expand=1") }
        if host.contains("gitlab") {
            return URL(string: "\(root)/-/merge_requests/new?merge_request%5Bsource_branch%5D=\(q(branch))&merge_request%5Btarget_branch%5D=\(q(base))")
        }
        if host.contains("bitbucket") { return URL(string: "\(root)/pull-requests/new?source=\(q(branch))&dest=\(q(base))") }
        return nil
    }
}

/// Pull requests mediante la herramienta oficial `gh`, con la sesión que el usuario ya tenga.
public enum GitHubCLI {
    public static var path = Command.find("gh")
    private static func run(_ r: Repository, _ args: [String], input: String? = nil, timeout: Double) -> CommandResult {
        guard let path else { return CommandResult(status: 127, out: Data(), err: "No se encontró gh") }
        return Command.run(path, args, in: r.root, env: ["GH_PROMPT_DISABLED": "1", "NO_COLOR": "1", "GH_NO_UPDATE_NOTIFIER": "1"].merging(r.environment) { $1 },
                           input: input.map { Data($0.utf8) }, timeout: timeout)
    }
    public enum Lookup: Equatable { case none, found(PullRequest), failed(String) }
    public static func current(_ r: Repository, branch: String) -> Lookup {
        let x = run(r, ["pr", "view", branch, "--json", "number,title,state,url,isDraft,baseRefName,reviewDecision,statusCheckRollup"], timeout: 20)
        if x.ok, let pr = PullRequest.parse(x.out) { return .found(pr) }
        return x.err.contains("no pull requests found") ? .none : .failed(x.message)
    }
    /// La rama ya debe estar publicada.
    public static func create(_ r: Repository, branch: String, base: String, title: String, body: String, draft: Bool) -> CommandResult {
        run(r, ["pr", "create", "--head", branch, "--base", base, "--title", title, "--body-file", "-"] + (draft ? ["--draft"] : []), input: body, timeout: 60)
    }
}
