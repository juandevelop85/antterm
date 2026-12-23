import Foundation

public struct GitRef: Equatable, Hashable {
    public enum Kind { case head, local, remote, tag }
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
    public enum Source { case chosen, config, reflog, defaultBranch }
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
    public var staged: [FileChange] { changes.filter(\.isStaged) }
    public var unstaged: [FileChange] { changes.filter(\.isUnstaged) }
    public var conflicts: Int { changes.filter(\.isConflict).count }
    /// El upstream es la copia remota de esta misma rama (y no, p. ej., origin/main).
    public var isPublished: Bool {
        guard let branch, let upstream, let i = upstream.firstIndex(of: "/") else { return false }
        return upstream[upstream.index(after: i)...] == branch
    }
}

/// Operaciones sobre un repositorio. Bloqueantes: usar fuera del hilo principal.
public final class Repository {
    public let root: String, gitDir: String, commonDir: String
    private static let git = Command.find("git")
    /// PATH para hooks; vacío en lecturas.
    public var environment: [String: String] = [:]

    private init(root: String, gitDir: String, commonDir: String) { self.root = root; self.gitDir = gitDir; self.commonDir = commonDir }

    public static func discover(at dir: String) -> Repository? {
        guard let git else { return nil }
        let r = Command.run(git, ["rev-parse", "--path-format=absolute", "--show-toplevel", "--git-dir", "--git-common-dir"], in: dir,
                            env: ["LC_ALL": "C", "GIT_OPTIONAL_LOCKS": "0"], timeout: 5)
        let l = r.text.split(separator: "\n").map(String.init)
        return r.ok && l.count == 3 ? Repository(root: l[0], gitDir: l[1], commonDir: l[2]) : nil
    }

    /// Lecturas automáticas: sin bloqueos y sin ejecutar programas definidos por el repositorio
    /// (fsmonitor, verificación de firmas, diff externo).
    public func read(_ args: [String], timeout: Double = 15) -> CommandResult {
        guard let git = Self.git else { return CommandResult(status: 127, out: Data(), err: "No se encontró git") }
        return Command.run(git, ["--no-pager", "--literal-pathspecs", "-c", "core.fsmonitor=false", "-c", "log.showSignature=false",
                                 "-c", "core.quotePath=false", "-c", "color.ui=false"] + args,
                           in: root, env: ["LC_ALL": "C", "GIT_OPTIONAL_LOCKS": "0", "GIT_TERMINAL_PROMPT": "0"], timeout: timeout)
    }
    /// Acciones pedidas por el usuario.
    public func write(_ args: [String], input: String? = nil, timeout: Double = 120) -> CommandResult {
        guard let git = Self.git else { return CommandResult(status: 127, out: Data(), err: "No se encontró git") }
        // Solo con rutas: `git stash -u` usa por dentro el patrón «:/» y falla en modo literal.
        let literal = args.contains("--") ? ["--literal-pathspecs"] : []
        return Command.run(git, ["--no-pager"] + literal + args, in: root,
                           env: ["LC_CTYPE": "en_US.UTF-8", "GIT_TERMINAL_PROMPT": "0", "GIT_EDITOR": "true", "GIT_SEQUENCE_EDITOR": "true"].merging(environment) { $1 },
                           input: input.map { Data($0.utf8) }, timeout: timeout)
    }

    // MARK: Lectura

    public func snapshot(scope: GraphScope = .branch, limit: Int = 200, base chosen: String? = nil) -> RepoSnapshot? {
        var s = RepoSnapshot()
        let st = read(["status", "--porcelain=v2", "--branch", "-z", "--untracked-files=normal"])
        guard st.ok else { return nil }
        Self.parseStatus(st.text, into: &s)
        s.operation = operation
        let refs = read(["for-each-ref", "--sort=-committerdate", "--count=400", "--format=%(refname)", "refs/heads", "refs/remotes"])
        s.branches = refs.text.split(separator: "\n").compactMap {
            if $0.hasPrefix("refs/heads/") { return Branch(name: String($0.dropFirst(11)), isRemote: false) }
            if $0.hasPrefix("refs/remotes/"), !$0.hasSuffix("/HEAD") { return Branch(name: String($0.dropFirst(13)), isRemote: true) }
            return nil
        }
        s.stashes = read(["stash", "list", "--format=%H"]).text.split(separator: "\n").count
        s.remote = remoteName(for: s)
        if let r = s.remote { s.remoteURL = read(["remote", "get-url", r]).line }
        guard s.head != nil else { return s }

        s.base = findBase(s, chosen)
        if let b = s.base {
            s.own = Set(read(["rev-list", "--max-count=2000", "\(b.name)..HEAD", "--"]).text.split(separator: "\n").map(String.init))
        }
        var revs: [String]
        switch scope {
        case .branch: revs = ["HEAD"] + [s.upstream.map { "refs/remotes/" + $0 }, s.base?.name].compactMap { $0 }.filter { exists($0) }
        case .all: revs = ["--branches", "--remotes", "--tags", "HEAD"]
        case .compare(let r): revs = ["HEAD"] + (exists(r) ? [r] : [])
        }
        let log = read(["log", "--topo-order", "--decorate=full", "--max-count=\(limit + 1)", "-z", "--format=%H%x1f%P%x1f%an%x1f%at%x1f%D%x1f%s"] + revs + ["--"])
        s.commits = Self.parseLog(log.text)
        if s.commits.count > limit { s.commits.removeLast(); s.hasMore = true }
        return s
    }

    private func exists(_ ref: String) -> Bool { !ref.hasPrefix("-") && read(["rev-parse", "--verify", "--quiet", ref + "^{commit}"]).ok }

    private var operation: Operation? {
        func has(_ n: String) -> Bool { FileManager.default.fileExists(atPath: gitDir + "/" + n) }
        if has("rebase-merge") || has("rebase-apply") { return .rebase }
        if has("CHERRY_PICK_HEAD") { return .cherryPick }
        if has("REVERT_HEAD") { return .revert }
        if has("MERGE_HEAD") { return .merge }
        // Secuencia de varios commits detenida sin HEAD pendiente.
        if let todo = try? String(contentsOfFile: gitDir + "/sequencer/todo", encoding: .utf8) { return todo.hasPrefix("revert") ? .revert : .cherryPick }
        return nil
    }

    private func config(_ key: String) -> String? { let r = read(["config", "--get", key]); return r.ok && !r.line.isEmpty ? r.line : nil }

    private func remoteName(for s: RepoSnapshot) -> String? {
        if let b = s.branch, let r = config("branch.\(b).remote"), r != "." { return r }
        let all = read(["remote"]).text.split(separator: "\n").map(String.init)
        return all.contains("origin") ? "origin" : all.first
    }

    /// Git no guarda de qué rama nació otra; se deduce por orden de fiabilidad.
    private func findBase(_ s: RepoSnapshot, _ chosen: String?) -> BranchBase? {
        let names = Set(s.branches.map(\.name))
        let remote = s.remote ?? "origin"
        /// Prefiere la copia local, si existe.
        func resolve(_ raw: String) -> String? {
            let n = raw.replacingOccurrences(of: "refs/heads/", with: "").replacingOccurrences(of: "refs/remotes/", with: "")
            if n == s.branch || n == s.branch.map({ "\(remote)/\($0)" }) { return nil }
            return names.contains(n) ? n : names.contains("\(remote)/\(n)") ? "\(remote)/\(n)" : nil
        }
        var found: (String, BranchBase.Source)?
        if let c = chosen.flatMap(resolve) { found = (c, .chosen) }
        if found == nil, let b = s.branch {
            if let c = config("branch.\(b).gh-merge-base").flatMap(resolve) { found = (c, .config) }
            else if let first = read(["reflog", "show", "--format=%gs", "refs/heads/\(b)", "--"]).text.split(separator: "\n").last,
                    let r = first.range(of: "Created from "), let c = resolve(String(first[r.upperBound...])) { found = (c, .reflog) }
        }
        if found == nil {
            var main = read(["symbolic-ref", "--quiet", "--short", "refs/remotes/\(remote)/HEAD"]).line
            if main.hasPrefix(remote + "/") { main = String(main.dropFirst(remote.count + 1)) }
            let candidates = (main.isEmpty ? [] : [main]) + ["main", "master", "trunk", "develop"]
            // En la propia rama principal no hay origen que mostrar.
            if let m = candidates.first(where: { names.contains($0) || names.contains("\(remote)/\($0)") }), m != s.branch, let c = resolve(m) { found = (c, .defaultBranch) }
        }
        guard let (name, source) = found else { return nil }
        let mb = read(["merge-base", "HEAD", name])
        let counts = read(["rev-list", "--left-right", "--count", "HEAD...\(name)", "--"]).line.split(whereSeparator: \.isWhitespace).compactMap { Int($0) }
        guard mb.ok, counts.count == 2 else { return nil }
        return BranchBase(name: name, source: source, mergeBase: mb.line, ahead: counts[0], behind: counts[1])
    }

    static func parseStatus(_ text: String, into s: inout RepoSnapshot) {
        var it = text.split(separator: "\0", omittingEmptySubsequences: true).makeIterator()
        while let e = it.next() {
            func rest(_ n: Int) -> String { e.split(separator: " ", maxSplits: n, omittingEmptySubsequences: false).last.map(String.init) ?? "" }
            let xy = Array(e.dropFirst(2).prefix(2))
            switch e.first {
            case "#":
                let p = e.split(separator: " ").map(String.init)
                guard p.count >= 3 else { continue }
                switch p[1] {
                case "branch.oid": s.head = p[2] == "(initial)" ? nil : p[2]
                case "branch.head": s.branch = p[2] == "(detached)" ? nil : p[2]
                case "branch.upstream": s.upstream = p[2]
                case "branch.ab": if p.count >= 4 { s.ahead = abs(Int(p[2]) ?? 0); s.behind = abs(Int(p[3]) ?? 0) }
                default: break
                }
            case "1": s.changes.append(FileChange(path: rest(8), index: xy[0], worktree: xy[1]))
            case "2": let path = rest(9); s.changes.append(FileChange(path: path, original: it.next().map(String.init), index: xy[0], worktree: xy[1]))
            case "u": s.changes.append(FileChange(path: rest(10), index: xy[0], worktree: xy[1], isConflict: true))
            case "?": s.changes.append(FileChange(path: String(e.dropFirst(2)), index: "?", worktree: "?", isUntracked: true))
            default: break
            }
        }
    }
    static func parseLog(_ text: String) -> [Commit] {
        text.split(separator: "\0").compactMap { rec in
            let f = rec.split(separator: "\u{1f}", maxSplits: 5, omittingEmptySubsequences: false).map(String.init)
            guard f.count == 6 else { return nil }
            var refs: [GitRef] = []
            for r in f[4].components(separatedBy: ", ") where !r.isEmpty {
                if r == "HEAD" { refs.append(GitRef(kind: .head, name: "HEAD")) }
                else if r.hasPrefix("HEAD -> refs/heads/") { refs.append(GitRef(kind: .head, name: String(r.dropFirst(19)))) }
                else if r.hasPrefix("tag: refs/tags/") { refs.append(GitRef(kind: .tag, name: String(r.dropFirst(15)))) }
                else if r.hasPrefix("refs/heads/") { refs.append(GitRef(kind: .local, name: String(r.dropFirst(11)))) }
                else if r.hasPrefix("refs/remotes/"), !r.hasSuffix("/HEAD") { refs.append(GitRef(kind: .remote, name: String(r.dropFirst(13)))) }
            }
            return Commit(id: f[0], parents: f[1].split(separator: " ").map(String.init), author: f[2],
                          date: Date(timeIntervalSince1970: Double(f[3]) ?? 0), refs: refs, subject: f[5])
        }
    }

    private static let safeDiff = ["--no-ext-diff", "--no-textconv"]
    public func diff(_ c: FileChange, staged: Bool) -> String {
        if c.isUntracked {
            if c.path.hasSuffix("/") { return "Carpeta nueva sin seguimiento: \(c.path)" }
            return read(["diff"] + Self.safeDiff + ["--no-index", "--", "/dev/null", c.path]).text
        }
        return read(["diff"] + Self.safeDiff + (staged ? ["--cached", "-M"] : []) + ["--", c.path] + (staged ? [c.original].compactMap { $0 } : [])).text
    }
    public func show(_ hash: String) -> String {
        read(["show"] + Self.safeDiff + ["--stat", "--patch", "--format=commit %H%nAutor: %an <%ae>%nFecha: %ad%n%n%B", "--date=iso-local", hash, "--"]).text
    }
    public var lastMessage: String { read(["log", "-1", "--format=%B"]).line }

    // MARK: Acciones

    private func paths(_ c: [FileChange]) -> [String] { c.flatMap { [$0.path] + ($0.original.map { [$0] } ?? []) } }
    public func stage(_ c: [FileChange]) -> CommandResult { write(["add", "-A", "--"] + c.map(\.path)) }
    public func stageAll() -> CommandResult { write(["add", "-A"]) }
    public func unstage(_ c: [FileChange], hasHead: Bool) -> CommandResult {
        hasHead ? write(["restore", "--staged", "--"] + paths(c)) : write(["rm", "-r", "-q", "--cached", "--"] + paths(c))
    }
    /// Descarta cambios sin preparar. Los archivos nuevos van a la Papelera.
    public func discard(_ c: FileChange) -> CommandResult {
        guard c.isUntracked else { return write(["restore", "--worktree", "--", c.path]) }
        do {
            try FileManager.default.trashItem(at: URL(fileURLWithPath: root + "/" + c.path), resultingItemURL: nil)
            return CommandResult(status: 0, out: Data(), err: "")
        } catch { return CommandResult(status: 1, out: Data(), err: error.localizedDescription) }
    }
    public func commit(_ message: String, amend: Bool) -> CommandResult {
        write(["commit"] + (amend ? ["--amend"] : []) + ["-F", "-"], input: message, timeout: 600) // los hooks pueden tardar
    }
    public func undoCommit() -> CommandResult { write(["reset", "--soft", "HEAD~1"]) }
    public func fetch() -> CommandResult { write(["fetch", "--all"]) }
    public enum PullMode { case ffOnly, rebase, merge }
    public func pull(_ m: PullMode) -> CommandResult { write(["pull"] + (m == .ffOnly ? ["--ff-only"] : m == .rebase ? ["--rebase"] : ["--no-rebase", "--no-edit"])) }

    /// Siempre publica en una rama remota con el mismo nombre, nunca en el upstream si es otra (p. ej. origin/main).
    public func push(_ s: RepoSnapshot, forceWithLease: Bool = false) -> CommandResult {
        guard let b = s.branch else { return CommandResult(status: 1, out: Data(), err: "HEAD no está en ninguna rama.") }
        let triangular = config("branch.\(b).pushRemote") ?? config("remote.pushDefault")
        guard let remote = triangular ?? s.remote else { return CommandResult(status: 1, out: Data(), err: "El repositorio no tiene ningún remoto.") }
        let track = !s.isPublished && (s.upstream == nil || triangular == nil)
        return write(["push"] + (track ? ["-u"] : []) + (forceWithLease ? ["--force-with-lease"] : []) + [remote, "refs/heads/\(b):refs/heads/\(b)"], timeout: 600)
    }
    public func switchTo(_ b: Branch, locals: Set<String>) -> CommandResult {
        guard b.isRemote else { return write(["switch", b.name]) }
        let short = b.name.split(separator: "/", maxSplits: 1).last.map(String.init) ?? b.name
        return locals.contains(short) ? write(["switch", short]) : write(["switch", "--track", b.name])
    }
    public func detach(at hash: String) -> CommandResult { write(["switch", "--detach", hash]) }
    public func createBranch(_ name: String, at hash: String?) -> CommandResult {
        guard !name.hasPrefix("-"), read(["check-ref-format", "--branch", name]).ok else {
            return CommandResult(status: 1, out: Data(), err: "«\(name)» no es un nombre de rama válido.")
        }
        return write(["switch", "-c", name] + (hash.map { [$0] } ?? []))
    }
    /// Los commits deben ir del más antiguo al más reciente.
    public func cherryPick(_ c: [Commit]) -> CommandResult { sequence("cherry-pick", c) }
    public func revert(_ c: [Commit]) -> CommandResult { sequence("revert", c.reversed(), ["--no-edit"]) }
    private func sequence(_ verb: String, _ c: [Commit], _ extra: [String] = []) -> CommandResult {
        let merges = c.filter { $0.parents.count > 1 }.count
        if merges > 0 && merges < c.count {
            return CommandResult(status: 1, out: Data(), err: "La selección mezcla commits normales y de fusión; aplícalos por separado.")
        }
        return write([verb] + extra + (merges > 0 ? ["-m", "1"] : []) + c.map(\.id))
    }
    public func rebase(onto b: String) -> CommandResult { write(["rebase", b]) }
    public func merge(_ b: String) -> CommandResult { write(["merge", "--no-edit", b]) }
    public func stash() -> CommandResult { write(["stash", "push", "--include-untracked"]) }
    public func stashPop() -> CommandResult { write(["stash", "pop"]) }
    public enum Step: String { case `continue`, skip, abort }
    public func resolve(_ op: Operation, _ step: Step) -> CommandResult { write([op.rawValue, "--\(step.rawValue)"]) }
}
