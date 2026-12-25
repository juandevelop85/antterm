import AntBridge
import Foundation

public struct GitRef: Equatable, Hashable {
    public enum Kind: Int { case head, local, remote, tag }
    public var kind: Kind, name: String
}
public struct Commit: Equatable, Identifiable {
    public var id: String, parents: [String], author: String, date: Date, refs: [GitRef], subject: String
    public var short: String { String(id.prefix(7)) }
    public init(id: String, parents: [String], author: String = "", date: Date = Date(timeIntervalSince1970: 0), refs: [GitRef] = [], subject: String = "") {
        self.id = id; self.parents = parents; self.author = author; self.date = date; self.refs = refs; self.subject = subject
    }
}
public struct FileChange: Equatable, Identifiable {
    public var path: String
    public var original: String? = nil
    /// Letras de `git status`: índice y árbol de trabajo («.» sin cambios).
    public var index: Character, worktree: Character
    public var isUntracked = false, isConflict = false
    public var id: String { path }
    public var isStaged: Bool { !isUntracked && !isConflict && index != "." }
    public var isUnstaged: Bool { isUntracked || isConflict || worktree != "." }
}
public struct BranchBase: Equatable {
    public enum Source: Int { case chosen, config, reflog, defaultBranch }
    public var name: String, source: Source, mergeBase: String, ahead: Int, behind: Int
}
public struct Branch: Equatable, Identifiable, Hashable {
    public var name: String, isRemote: Bool
    public var id: String { (isRemote ? "r/" : "l/") + name }
}
public enum Operation: String { case merge, rebase, cherryPick = "cherry-pick", revert }
public enum GraphScope: Equatable, Hashable { case branch, all, compare(String) }

public struct RepoSnapshot: Equatable {
    public var branch: String?, head: String?
    public var upstream: String?, ahead = 0, behind = 0
    public var base: BranchBase?
    public var own: Set<String> = []
    public var changes: [FileChange] = []
    public var operation: Operation?
    public var branches: [Branch] = []
    public var stashes = 0
    public var remote: String?, remoteURL: String?
    public var commits: [Commit] = []
    public var hasMore = false
    public init() {}
    /// Mismo orden que `snapshot` en rust/ffi/src/git.rs.
    init(_ r: inout Reader) {
        branch = r.text(); head = r.text(); upstream = r.text(); ahead = r.int(); behind = r.int()
        base = r.opt { BranchBase(name: $0.str(), source: .init(rawValue: $0.int())!, mergeBase: $0.str(), ahead: $0.int(), behind: $0.int()) }
        own = Set(r.list { $0.str() })
        changes = r.list {
            FileChange(path: $0.str(), original: $0.text(), index: $0.letter(), worktree: $0.letter(), isUntracked: $0.bool(), isConflict: $0.bool())
        }
        operation = r.opt { Operation(rawValue: $0.str())! }
        branches = r.list { Branch(name: $0.str(), isRemote: $0.bool()) }
        stashes = r.int(); remote = r.text(); remoteURL = r.text()
        commits = r.list {
            Commit(id: $0.str(), parents: $0.list { $0.str() }, author: $0.str(), date: Date(timeIntervalSince1970: Double($0.int())),
                   refs: $0.list { GitRef(kind: .init(rawValue: $0.int())!, name: $0.str()) }, subject: $0.str())
        }
        hasMore = r.bool()
    }
    public var staged: [FileChange] { changes.filter(\.isStaged) }
    public var unstaged: [FileChange] { changes.filter(\.isUnstaged) }
    public var conflicts: Int { changes.filter(\.isConflict).count }
    /// El upstream es la copia remota de esta misma rama (y no, p. ej., origin/main).
    public var isPublished: Bool {
        guard let branch, let upstream, let i = upstream.firstIndex(of: "/") else { return false }
        return upstream[upstream.index(after: i)...] == branch
    }
}

extension Reader {
    fileprivate mutating func letter() -> Character { Unicode.Scalar(UInt32(int())).map(Character.init) ?? "." }
}
extension Writer {
    /// El grafo y las acciones solo necesitan la identidad y los padres.
    mutating func commits(_ c: [Commit]) { list(c) { $0.str($1.id); $0.strings($1.parents) } }
    fileprivate mutating func change(_ c: FileChange) {
        str(c.path); opt(c.original)
        int(Int(c.index.unicodeScalars.first!.value)); int(Int(c.worktree.unicodeScalars.first!.value))
        bool(c.isUntracked); bool(c.isConflict)
    }
}

/// Operaciones sobre un repositorio. Bloqueantes: usar fuera del hilo principal.
public final class Repository {
    public let root: String, gitDir: String, commonDir: String
    /// PATH para hooks; vacío en lecturas.
    public var environment: [String: String] = [:]

    public static func discover(at dir: String) -> Repository? {
        var r = git("discover") { $0.str(dir) }
        return r.opt { Repository(&$0) }
    }
    private init(_ r: inout Reader) { root = r.str(); gitDir = r.str(); commonDir = r.str() }

    // MARK: Lectura

    public func snapshot(scope: GraphScope = .branch, limit: Int = 200, base: String? = nil) -> RepoSnapshot? {
        var r = git("snapshot", in: self) {
            switch scope {
            case .branch: $0.int(0)
            case .all: $0.int(1)
            case .compare(let b): $0.int(2); $0.str(b)
            }
            $0.int(limit); $0.opt(base)
        }
        return r.opt { RepoSnapshot(&$0) }
    }
    public func diff(_ c: FileChange, staged: Bool) -> String { var r = git("diff", in: self) { $0.change(c); $0.bool(staged) }; return r.str() }
    public func show(_ hash: String) -> String { var r = git("show", in: self) { $0.str(hash) }; return r.str() }
    public var lastMessage: String { var r = git("lastMessage", in: self); return r.str() }

    // MARK: Acciones

    func act(_ op: String, _ arguments: (inout Writer) -> Void = { _ in }) -> CommandResult {
        var r = git(op, in: self, arguments)
        return CommandResult(&r)
    }
    public func stage(_ c: [FileChange]) -> CommandResult { act("stage") { $0.list(c) { $0.change($1) } } }
    public func stageAll() -> CommandResult { act("stageAll") }
    public func unstage(_ c: [FileChange], hasHead: Bool) -> CommandResult { act("unstage") { $0.list(c) { $0.change($1) }; $0.bool(hasHead) } }
    /// Descarta cambios sin preparar. Los archivos nuevos van a la Papelera, que es cosa del sistema.
    public func discard(_ c: FileChange) -> CommandResult {
        guard c.isUntracked else { return act("discard") { $0.change(c) } }
        do {
            try FileManager.default.trashItem(at: URL(fileURLWithPath: root + "/" + c.path), resultingItemURL: nil)
            return CommandResult(status: 0, out: Data(), err: "")
        } catch { return CommandResult(status: 1, out: Data(), err: error.localizedDescription) }
    }
    public func commit(_ message: String, amend: Bool) -> CommandResult { act("commit") { $0.str(message); $0.bool(amend) } }
    public func undoCommit() -> CommandResult { act("undoCommit") }
    public func fetch() -> CommandResult { act("fetch") }
    public enum PullMode: Int { case ffOnly, rebase, merge }
    public func pull(_ m: PullMode) -> CommandResult { act("pull") { $0.int(m.rawValue) } }
    /// Siempre publica en una rama remota con el mismo nombre, nunca en el upstream si es otra (p. ej. origin/main).
    public func push(_ s: RepoSnapshot, forceWithLease: Bool = false) -> CommandResult {
        act("push") { $0.opt(s.branch); $0.opt(s.upstream); $0.opt(s.remote); $0.bool(forceWithLease) }
    }
    public func switchTo(_ b: Branch, locals: Set<String>) -> CommandResult { act("switch") { $0.str(b.name); $0.bool(b.isRemote); $0.strings(locals) } }
    public func detach(at hash: String) -> CommandResult { act("detach") { $0.str(hash) } }
    public func createBranch(_ name: String, at hash: String?) -> CommandResult { act("createBranch") { $0.str(name); $0.opt(hash) } }
    /// Los commits deben ir del más antiguo al más reciente.
    public func cherryPick(_ c: [Commit]) -> CommandResult { act("cherryPick") { $0.commits(c) } }
    public func revert(_ c: [Commit]) -> CommandResult { act("revert") { $0.commits(c) } }
    public func rebase(onto b: String) -> CommandResult { act("rebase") { $0.str(b) } }
    public func merge(_ b: String) -> CommandResult { act("merge") { $0.str(b) } }
    public func stash() -> CommandResult { act("stash") }
    public func stashPop() -> CommandResult { act("stashPop") }
    public enum Step: Int { case `continue`, skip, abort }
    public func resolve(_ op: Operation, _ step: Step) -> CommandResult { act("resolve") { $0.str(op.rawValue); $0.int(step.rawValue) } }
}
