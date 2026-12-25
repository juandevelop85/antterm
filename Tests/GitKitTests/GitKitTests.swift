import Foundation
import Testing
@testable import GitKit

/// Repositorio temporal aislado de la configuración del usuario; el remoto es una carpeta local.
private final class Sandbox {
    let dir: String, work: String
    var repo: Repository!
    static let env = ["GIT_CONFIG_GLOBAL": "/dev/null", "GIT_CONFIG_SYSTEM": "/dev/null", "GIT_AUTHOR_NAME": "Ana", "GIT_AUTHOR_EMAIL": "ana@example.com",
                      "GIT_COMMITTER_NAME": "Ana", "GIT_COMMITTER_EMAIL": "ana@example.com", "LC_ALL": "C"]
    init(remote: Bool = false) throws {
        dir = NSTemporaryDirectory() + "ant-git-" + UUID().uuidString; work = dir + "/con espacio ñ"
        try FileManager.default.createDirectory(atPath: work, withIntermediateDirectories: true)
        git("init", "-q", "-b", "main")
        if remote { git("init", "-q", "--bare", "-b", "main", dir + "/remoto.git"); git("remote", "add", "origin", dir + "/remoto.git") }
        repo = try #require(Repository.discover(at: work)); repo.environment = Self.env
    }
    deinit { try? FileManager.default.removeItem(atPath: dir) }
    @discardableResult func git(_ a: String...) -> String {
        let r = Command.run(Command.find("git")!, a, in: work, env: Self.env); if !r.ok { Issue.record("git \(a): \(r.message)") }; return r.line
    }
    func file(_ n: String, _ s: String) { try! s.write(toFile: work + "/" + n, atomically: true, encoding: .utf8) }
    func commit(_ n: String, _ s: String? = nil) { file(n, s ?? n); git("add", "-A"); git("commit", "-qm", n) }
    var snap: RepoSnapshot { repo.snapshot()! }
    func subjects(_ n: Int = 9) -> [String] { git("log", "-\(n)", "--format=%s").split(separator: "\n").map(String.init) }
}

@Suite struct GraphTests {
    private func c(_ id: String, _ p: String...) -> Commit { Commit(id: id, parents: p) }
    @Test func linear() {
        let r = Graph.layout([c("b", "a"), c("a")])
        #expect(r.map(\.column) == [0, 0] && r[1].segments == [GraphSegment(from: 0, to: 0, color: 0, top: true)])
    }
    @Test func forkAndMerge() {
        // M fusiona f en b; ambos salen de a.
        let r = Graph.layout([c("M", "b", "f"), c("f", "a"), c("b", "a"), c("a")])
        #expect(r.map(\.column) == [0, 1, 0, 1] || r.map(\.column) == [0, 1, 0, 0])
        #expect(r[0].segments.filter { !$0.top }.map(\.to) == [0, 1])
        #expect(r[3].segments.allSatisfy { $0.top && $0.to == r[3].column })
        #expect(Set(r.prefix(3).map(\.color)).count == 2)
    }
    /// Todo carril que sale por abajo de una fila entra por arriba en la siguiente.
    @Test func continuity() {
        let r = Graph.layout([c("h", "g"), c("x", "y", "z", "w"), c("g", "z"), c("w", "y"), c("z", "y"), c("y", "a"), c("q"), c("a")])
        for (a, b) in zip(r, r.dropFirst()) {
            #expect(Set(a.segments.filter { !$0.top }.map(\.to)) == Set(b.segments.filter(\.top).map(\.from)))
        }
    }
}

@Suite struct RepositoryTests {
    @Test func outsideRepo() { #expect(Repository.discover(at: "/usr/share") == nil) }
    @Test func unbornStageUnstageCommit() throws {
        let s = try Sandbox(); s.file("a ñ.txt", "x"); s.file("-raro*.txt", "y")
        var n = s.snap; #expect(n.head == nil && n.branch == "main" && n.changes.count == 2 && n.changes.allSatisfy(\.isUntracked))
        #expect(s.repo.stage(n.changes).ok); n = s.snap; #expect(n.staged.count == 2 && n.unstaged.isEmpty)
        #expect(s.repo.unstage([n.staged[0]], hasHead: false).ok); #expect(s.snap.staged.count == 1)
        #expect(s.repo.stageAll().ok && s.repo.commit("Título\n\n# no es comentario", amend: false).ok)
        #expect(s.repo.lastMessage == "Título\n\n# no es comentario" && s.snap.changes.isEmpty)
        #expect(s.repo.commit("Otro", amend: true).ok && s.subjects() == ["Otro"])
        #expect(!s.repo.commit("vacío", amend: false).ok)
    }
    @Test func statusRenameDiffDiscard() throws {
        let s = try Sandbox(); s.commit("uno", "1\n2\n3\n4\n5\n"); s.commit("dos")
        s.git("mv", "uno", "tres"); s.file("dos", "cambio\n")
        let n = s.snap
        #expect(n.staged.first?.path == "tres" && n.staged.first?.original == "uno" && n.unstaged.map(\.path) == ["dos"])
        #expect(s.repo.diff(n.unstaged[0], staged: false).contains("+cambio"))
        #expect(s.repo.discard(n.unstaged[0]).ok && s.repo.unstage(n.staged, hasHead: true).ok)
        #expect(Set(s.snap.changes.map(\.path)) == ["uno", "tres"])
        s.file("nuevo", "hola\n"); #expect(s.repo.diff(s.snap.changes.first { $0.path == "nuevo" }!, staged: false).contains("+hola"))
    }
    @Test func originFromReflogAndDefault() throws {
        let s = try Sandbox(); s.commit("m1"); s.git("branch", "develop"); s.commit("m2")
        s.git("switch", "-q", "develop"); s.commit("d1")
        #expect(s.repo.createBranch("feature/x", at: nil).ok); s.commit("f1"); s.commit("f2")
        // Creada desde HEAD: el reflog no dice la rama, se usa la principal.
        var b = try #require(s.snap.base)
        #expect(b.name == "main" && b.source == .defaultBranch && b.ahead == 3 && b.behind == 1)
        s.git("switch", "-qc", "feature/y", "develop"); s.commit("y1")
        b = try #require(s.snap.base)
        #expect(b.name == "develop" && b.source == .reflog && b.ahead == 1 && b.behind == 0 && b.mergeBase == s.git("rev-parse", "develop"))
        #expect(s.snap.own == [s.git("rev-parse", "HEAD")])
        let chosen = try #require(s.repo.snapshot(base: "main")?.base); #expect(chosen.name == "main" && chosen.source == .chosen)
        s.git("switch", "-q", "main"); #expect(s.snap.base == nil)
    }
    @Test func graphScopes() throws {
        let s = try Sandbox(); s.commit("a"); s.git("tag", "v1"); s.git("switch", "-qc", "otra"); s.commit("o"); s.git("switch", "-q", "main"); s.commit("b")
        #expect(s.repo.snapshot(scope: .branch)!.commits.map(\.subject) == ["b", "a"])
        let all = s.repo.snapshot(scope: .all)!.commits; #expect(Set(all.map(\.subject)) == ["a", "b", "o"])
        #expect(all.first { $0.subject == "a" }!.refs == [GitRef(kind: .tag, name: "v1")] && all.first { $0.subject == "b" }!.refs == [GitRef(kind: .head, name: "main")])
        #expect(s.repo.snapshot(scope: .compare("otra"))!.commits.count == 3)
        let one = s.repo.snapshot(limit: 1)!; #expect(one.commits.count == 1 && one.hasMore)
    }
    @Test func cherryPickOrderAndRevert() throws {
        let s = try Sandbox(); s.commit("base"); s.git("switch", "-qc", "f"); s.commit("p1"); s.commit("p2"); s.git("switch", "-q", "main")
        let picks = s.repo.snapshot(scope: .compare("f"))!.commits.filter { $0.subject.hasPrefix("p") }
        #expect(s.repo.cherryPick(picks.reversed()).ok && s.subjects() == ["p2", "p1", "base"])
        #expect(s.repo.revert([s.snap.commits[0]]).ok && s.subjects(1) == ["Revert \"p2\""])
        #expect(s.repo.undoCommit().ok && s.subjects(1) == ["p2"] && s.snap.staged.count == 1)
    }
    @Test func conflictAbortAndContinue() throws {
        let s = try Sandbox(); s.commit("t", "0\n"); s.git("switch", "-qc", "f"); s.file("t", "f\n"); s.git("commit", "-qam", "en f"); s.git("switch", "-q", "main"); s.file("t", "m\n"); s.git("commit", "-qam", "en main")
        let pick = s.repo.snapshot(scope: .compare("f"))!.commits.filter { $0.subject == "en f" }
        #expect(!s.repo.cherryPick(pick).ok); #expect(s.snap.operation == .cherryPick && s.snap.conflicts == 1)
        #expect(s.repo.resolve(.cherryPick, .abort).ok && s.snap.operation == nil && s.snap.changes.isEmpty)
        _ = s.repo.cherryPick(pick); s.file("t", "resuelto\n"); #expect(s.repo.stage(s.snap.changes).ok && s.repo.resolve(.cherryPick, .continue).ok)
        #expect(s.subjects(1) == ["en f"] && s.snap.operation == nil)
        #expect(!s.repo.merge("f").ok && s.snap.operation == .merge && s.repo.resolve(.merge, .abort).ok)
        #expect(!s.repo.rebase(onto: "f").ok && s.snap.operation == .rebase && s.repo.resolve(.rebase, .abort).ok && s.snap.branch == "main")
    }
    @Test func pushNeverTargetsForeignUpstream() throws {
        let s = try Sandbox(remote: true); s.commit("a"); #expect(s.repo.push(s.snap).ok)
        #expect(s.snap.upstream == "origin/main" && s.snap.isPublished)
        s.git("switch", "-qc", "f", "origin/main"); s.commit("f1")
        #expect(s.snap.upstream == "origin/main" && !s.snap.isPublished && s.snap.ahead == 1)
        let before = s.git("rev-parse", "origin/main")
        #expect(s.repo.push(s.snap).ok && s.snap.upstream == "origin/f" && s.snap.isPublished)
        #expect(s.git("ls-remote", "origin", "refs/heads/main").hasPrefix(before))
        s.git("commit", "-q", "--amend", "-m", "f1 bis"); #expect(!s.repo.push(s.snap).ok && s.repo.push(s.snap, forceWithLease: true).ok)
    }
    @Test func fetchPullAndRemoteBranches() throws {
        let s = try Sandbox(remote: true); s.commit("a"); _ = s.repo.push(s.snap)
        s.git("clone", "-q", s.dir + "/remoto.git", s.dir + "/otro")
        let o = s.dir + "/otro"; for a in [["commit", "-q", "--allow-empty", "-m", "remoto"], ["push", "-q"], ["switch", "-qc", "suya"], ["push", "-q", "-u", "origin", "suya"]] { s.git(["-C", o] + a) }
        #expect(s.repo.fetch().ok && s.snap.behind == 1 && s.repo.pull(.ffOnly).ok && s.subjects(1) == ["remoto"])
        let r = try #require(s.snap.branches.first { $0.name == "origin/suya" }); #expect(s.repo.switchTo(r, locals: ["main"]).ok && s.snap.branch == "suya")
    }
    @Test func stashDetachAndBadNames() throws {
        let s = try Sandbox(); s.commit("a"); s.file("n", "n"); #expect(s.repo.stash().ok && s.snap.stashes == 1 && s.snap.changes.isEmpty && s.repo.stashPop().ok && s.snap.changes.count == 1)
        #expect(!s.repo.createBranch("--force", at: nil).ok && !s.repo.createBranch("a..b", at: nil).ok)
        #expect(s.repo.detach(at: s.snap.head!).ok && s.snap.branch == nil && !s.repo.push(s.snap).ok)
    }
    /// Entrar en una carpeta no debe ejecutar programas que defina su .git/config.
    @Test func readsDoNotRunRepoPrograms() throws {
        let s = try Sandbox(); s.commit("a", "1\n"); s.file("a", "2\n")
        let mark = s.dir + "/ejecutado", script = s.dir + "/malo.sh"
        try "#!/bin/sh\ntouch '\(mark)'\n".write(toFile: script, atomically: true, encoding: .utf8); chmod(script, 0o755)
        for k in ["core.fsmonitor", "diff.external", "core.pager", "gpg.program"] { s.git("config", k, script) }
        s.git("config", "log.showSignature", "true"); try? FileManager.default.removeItem(atPath: mark)
        let n = s.snap; _ = s.repo.diff(n.changes[0], staged: false); _ = s.repo.show(n.head!)
        #expect(!FileManager.default.fileExists(atPath: mark))
    }
    @Test func hookFailureIsReported() throws {
        let s = try Sandbox(); s.commit("a"); let h = s.work + "/.git/hooks/pre-commit"
        try "#!/bin/sh\necho 'lint roto' >&2; exit 1\n".write(toFile: h, atomically: true, encoding: .utf8); chmod(h, 0o755)
        s.file("a", "z"); _ = s.repo.stageAll(); let r = s.repo.commit("x", amend: false); #expect(!r.ok && r.message == "lint roto")
    }
}
private extension Sandbox {
    func git(_ a: [String]) { let r = Command.run(Command.find("git")!, a, in: work, env: Self.env); if !r.ok { Issue.record("git \(a): \(r.message)") } }
}

@Suite(.serialized) struct PullRequestTests {
    @Test func remotes() {
        for u in ["git@github.com:org/app.git", "https://user:tok@github.com/org/app.git", "ssh://git@github.com:22/org/app"] {
            #expect(RemoteHost(u)?.newRequestURL(branch: "feat/a#1", base: "main")?.absoluteString == "https://github.com/org/app/compare/main...feat/a%231?expand=1")
        }
        #expect(RemoteHost("git@gitlab.com:g/s/app.git")?.newRequestURL(branch: "x", base: "main")?.absoluteString.contains("/g/s/app/-/merge_requests/new?") == true)
        #expect(RemoteHost("/tmp/remoto.git") == nil && RemoteHost("file:///tmp/a/b.git") == nil)
    }
    @Test func currentReadsChecks() throws {
        let j = #"{"number":7,"title":"T","state":"OPEN","url":"https://x","isDraft":true,"baseRefName":"main","reviewDecision":"APPROVED","statusCheckRollup":[{"status":"COMPLETED","conclusion":"SUCCESS"},{"status":"IN_PROGRESS","conclusion":""},{"state":"FAILURE"}]}"#
        let s = try Sandbox(), fake = s.dir + "/gh"
        func answer(_ script: String) throws { try "#!/bin/sh\n\(script)\n".write(toFile: fake, atomically: true, encoding: .utf8); chmod(fake, 0o755) }
        let old = GitHubCLI.path; GitHubCLI.path = fake; defer { GitHubCLI.path = old }
        try answer("cat <<'FIN'\n\(j)\nFIN")
        guard case .found(let p) = GitHubCLI.current(s.repo, branch: "f") else { Issue.record("sin PR"); return }
        #expect(p.number == 7 && p.title == "T" && p.state == "OPEN" && p.url == "https://x" && p.base == "main" && p.review == "APPROVED")
        #expect(p.passed == 1 && p.pending == 1 && p.failed == 1 && p.isDraft)
        try answer("echo 'no pull requests found for branch' >&2; exit 1"); #expect(GitHubCLI.current(s.repo, branch: "f") == .none)
        try answer("echo 'sin sesión' >&2; exit 1"); #expect(GitHubCLI.current(s.repo, branch: "f") == .failed("sin sesión"))
    }
    /// `gh` simulado: comprueba los argumentos exactos sin tocar GitHub.
    @Test func createUsesLiteralArguments() throws {
        let s = try Sandbox(); let fake = s.dir + "/gh", log = s.dir + "/log"
        try "#!/bin/sh\nprintf '%s|' \"$@\" > '\(log)'; cat >> '\(log)'; echo https://github.com/o/r/pull/1\n".write(toFile: fake, atomically: true, encoding: .utf8); chmod(fake, 0o755)
        let old = GitHubCLI.path; GitHubCLI.path = fake; defer { GitHubCLI.path = old }
        let r = GitHubCLI.create(s.repo, branch: "f", base: "main", title: "Hola $(rm) \"x\"", body: "línea 1\nlínea 2", draft: true)
        #expect(r.ok && r.line.hasSuffix("/pull/1"))
        #expect(try String(contentsOfFile: log, encoding: .utf8) == "pr|create|--head|f|--base|main|--title|Hola $(rm) \"x\"|--body-file|-|--draft|línea 1\nlínea 2")
    }
}
