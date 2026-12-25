import AntBridge
import Foundation

public struct PullRequest: Equatable {
    public let number: Int, title: String, state: String, url: String, base: String, review: String, isDraft: Bool
    public let passed: Int, failed: Int, pending: Int

    init(_ r: inout Reader) {
        number = r.int(); title = r.str(); state = r.str(); url = r.str(); base = r.str(); review = r.str(); isDraft = r.bool()
        passed = r.int(); failed = r.int(); pending = r.int()
    }
}

public struct RemoteHost: Equatable {
    public let host: String, path: String

    /// Entiende https://, ssh:// y git@host:ruta. Descarta credenciales.
    public init?(_ url: String) {
        var r = git("remoteHost") { $0.str(url) }
        guard r.bool() else { return nil }
        host = r.str(); path = r.str()
    }
    public var isGitHub: Bool { host == "github.com" || host.hasPrefix("github.") }

    /// Página web para crear la PR/MR.
    public func newRequestURL(branch: String, base: String) -> URL? {
        var r = git("newRequestURL") { $0.str(host); $0.str(path); $0.str(branch); $0.str(base) }
        return r.text().flatMap { URL(string: $0) }
    }
}

/// Pull requests mediante la herramienta oficial `gh`, con la sesión que el usuario ya tenga.
public enum GitHubCLI {
    /// Las pruebas lo sustituyen por un `gh` simulado.
    public static var path: String? {
        get { var r = git("ghPath"); return r.text() }
        set { _ = git("setGhPath") { $0.opt(newValue) } }
    }
    public enum Lookup: Equatable { case none, found(PullRequest), failed(String) }
    public static func current(_ repo: Repository, branch: String) -> Lookup {
        var r = git("currentPR", in: repo) { $0.str(branch) }
        switch r.int() {
        case 0: return .none
        case 1: return .found(PullRequest(&r))
        default: return .failed(r.str())
        }
    }
    /// La rama ya debe estar publicada.
    public static func create(_ repo: Repository, branch: String, base: String, title: String, body: String, draft: Bool) -> CommandResult {
        repo.act("createPR") { $0.str(branch); $0.str(base); $0.str(title); $0.str(body); $0.bool(draft) }
    }
}
