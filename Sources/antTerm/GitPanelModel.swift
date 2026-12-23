import AppKit
import GitKit
import SwiftUI

/// Estado del panel Git. Todo se publica en el hilo principal; Git corre en una cola serie.
final class GitPanelModel: ObservableObject {
    enum Tab: String, CaseIterable { case graph = "Grafo", changes = "Cambios", pr = "PR" }
    enum PRState: Equatable { case unknown, loading, none, found(PullRequest), failed(String) }
    struct Notice: Equatable { var text: String, isError: Bool }

    @Published private(set) var repo: Repository?
    @Published private(set) var snap = RepoSnapshot()
    @Published private(set) var rows: [GraphRow] = []
    @Published private(set) var busy: String?
    @Published var notice: Notice?
    @Published var tab = Tab.graph
    @Published var scope = GraphScope.branch { didSet { if scope != oldValue { limit = 200; selection = []; refresh() } } }
    @Published var selection: Set<String> = []
    @Published var message = ""
    @Published var amend = false { didSet { amendChanged(oldValue) } }
    @Published private(set) var pr = PRState.unknown
    @Published var prTitle = ""
    @Published var prBody = ""
    @Published var prDraft = false
    @Published var background = NSColor.windowBackgroundColor

    weak var window: NSWindow?
    var focusTerminal: () -> Void = {}
    var repositoryChanged: () -> Void = {}
    var isVisible = false { didSet { if isVisible && !oldValue { refresh(); loadPR() } } }

    private let queue = DispatchQueue(label: "antterm.git", qos: .userInitiated)
    private let pullRequests: Bool
    private var directory: String?
    private var limit = 200
    private var chosenBase: [String: String] = [:]
    private var refreshing = false, refreshAgain = false, lastRefresh = 0.0, lastDuration = 0.0, delayed = false
    private var watcher: Watcher?
    private var prKey = "", messageBeforeAmend = "", messageRoot = ""

    init(pullRequests: Bool) { self.pullRequests = pullRequests }
    func close() { watcher = nil; repositoryChanged = {}; focusTerminal = {} }

    // MARK: Seguimiento del directorio

    func follow(_ dir: String?) {
        guard let dir, dir != directory else { return }
        directory = dir
        queue.async { [weak self] in
            let r = Repository.discover(at: dir)
            DispatchQueue.main.async {
                guard let self, self.directory == dir, r?.root != self.repo?.root || r?.gitDir != self.repo?.gitDir else { return }
                self.open(r)
            }
        }
    }
    private func open(_ r: Repository?) {
        repo = r
        snap = RepoSnapshot(); rows = []; selection = []; notice = nil; pr = .unknown; prKey = ""; limit = 200
        scope = .branch; chosenBase = [:]
        // El borrador de commit pertenece a su repositorio.
        if let r, r.root != messageRoot { message = ""; amend = false; prTitle = ""; prBody = ""; messageRoot = r.root }
        watcher = r.map { r in Watcher(paths: Array(Set([r.root, r.gitDir, r.commonDir]))) { [weak self] in self?.changedOnDisk() } }
        repositoryChanged()
        refresh()
    }
    /// Agrupa ráfagas (npm install, compilaciones) según lo que cueste leer el repositorio.
    private func changedOnDisk() {
        guard isVisible, !delayed else { return }
        delayed = true
        let wait = max(0.2, lastRefresh + max(1, lastDuration * 4) - CACurrentMediaTime())
        DispatchQueue.main.asyncAfter(deadline: .now() + wait) { [weak self] in self?.delayed = false; self?.refresh() }
    }

    func refresh() {
        guard let repo, isVisible else { return }
        if refreshing { refreshAgain = true; return }
        refreshing = true
        let scope = scope, limit = limit, base = snap.branch.flatMap { chosenBase[$0] }
        queue.async { [weak self] in
            let t = CACurrentMediaTime()
            let s = repo.snapshot(scope: scope, limit: limit, base: base)
            let rows = s.map { Graph.layout($0.commits) } ?? []
            let spent = CACurrentMediaTime() - t
            DispatchQueue.main.async {
                guard let self else { return }
                self.refreshing = false; self.lastRefresh = CACurrentMediaTime(); self.lastDuration = spent
                if repo === self.repo {
                    if let s { if s != self.snap { self.snap = s; self.rows = rows; self.selection.formIntersection(s.commits.map(\.id)) } }
                    else { self.notice = Notice(text: "No se pudo leer el repositorio.", isError: true) }
                    self.loadPR()
                }
                if self.refreshAgain || repo !== self.repo { self.refreshAgain = false; self.refresh() }
            }
        }
    }
    func loadMore() { limit += 300; refresh() }
    func chooseBase(_ name: String?) { if let b = snap.branch { chosenBase[b] = name; refresh() } }

    // MARK: Ejecución

    /// Ejecuta una acción, muestra su resultado y refresca.
    private func run(_ title: String, done: String? = nil, _ body: @escaping (Repository) -> CommandResult, then: ((CommandResult) -> Void)? = nil) {
        guard let repo, busy == nil else { return }
        busy = title; notice = nil
        queue.async { [weak self] in
            repo.environment = ["PATH": Command.loginPath]
            let r = body(repo)
            DispatchQueue.main.async {
                guard let self else { return }
                self.busy = nil
                if repo === self.repo {
                    self.notice = r.ok ? done.map { Notice(text: $0, isError: false) } : Notice(text: r.message, isError: true)
                    then?(r)
                }
                self.refresh()
            }
        }
    }

    // MARK: Cambios y commits

    func stage(_ c: [FileChange]) { run("Preparando…") { $0.stage(c) } }
    func stageAll() { run("Preparando…") { $0.stageAll() } }
    func unstage(_ c: [FileChange]) { let h = snap.head != nil; run("Quitando…") { $0.unstage(c, hasHead: h) } }
    func discard(_ c: FileChange) {
        confirm(c.isUntracked ? "¿Mover «\(c.path)» a la Papelera?" : "¿Descartar los cambios de «\(c.path)»?",
                c.isUntracked ? "Git no guarda copia de este archivo." : "Se perderán los cambios sin preparar. No se puede deshacer.", "Descartar") { [weak self] in
            self?.run("Descartando…") { $0.discard(c) }
        }
    }
    var canCommit: Bool {
        busy == nil && !message.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && snap.conflicts == 0 && (amend || !snap.staged.isEmpty || snap.operation == .merge)
    }
    func commit(push: Bool = false) {
        guard canCommit else { return }
        let m = message, a = amend
        run("Creando commit…", done: "Commit creado.", { $0.commit(m, amend: a) }) { [weak self] r in
            guard r.ok, let self else { return }
            messageBeforeAmend = ""; amend = false; message = ""
            if push { self.push() }
        }
    }
    private func amendChanged(_ old: Bool) {
        guard amend != old, let repo else { return }
        if amend {
            messageBeforeAmend = message
            queue.async { [weak self] in
                let last = repo.lastMessage
                DispatchQueue.main.async { if let self, self.amend, repo === self.repo { self.message = last } }
            }
        } else { message = messageBeforeAmend }
    }
    func undoCommit() {
        confirm("¿Deshacer el último commit?", "Sus cambios quedarán preparados para volver a confirmarlos." + (snap.isPublished && snap.ahead == 0 ? "\n\nYa está publicado: después tendrás que forzar el push." : ""), "Deshacer") { [weak self] in
            self?.run("Deshaciendo…", done: "Commit deshecho; los cambios siguen preparados.") { $0.undoCommit() }
        }
    }
    func stash() { run("Guardando en stash…", done: "Cambios guardados en el stash.") { $0.stash() } }
    func stashPop() { run("Recuperando stash…") { $0.stashPop() } }

    // MARK: Remoto

    func fetch() { run("Descargando…", done: "Actualizado con el remoto.") { $0.fetch() } }
    func pull(_ m: Repository.PullMode = .ffOnly) { run("Integrando cambios…", done: "Rama actualizada.") { $0.pull(m) } }
    func push() {
        run("Publicando…", done: "Rama publicada.", { r in
            // Relee: puede venir justo después de un commit.
            guard let s = r.snapshot(limit: 1) else { return CommandResult(status: 1, out: Data(), err: "No se pudo leer el repositorio.") }
            return r.push(s)
        }) { [weak self] _ in self?.reloadPR() }
    }
    func forcePush() {
        let s = snap
        confirm("¿Forzar el push de «\(s.branch ?? "")»?", "Reescribe la rama remota. Se usa --force-with-lease: se rechazará si alguien ha publicado cambios que no tienes.", "Forzar push") { [weak self] in
            self?.run("Publicando…", done: "Rama publicada.") { $0.push(s, forceWithLease: true) }
        }
    }

    // MARK: Ramas e historia

    /// Selección en orden cronológico (el grafo va de reciente a antiguo).
    var selected: [Commit] { snap.commits.filter { selection.contains($0.id) }.reversed() }
    func toggle(_ c: Commit, extend: Bool) {
        if extend { selection.formSymmetricDifference([c.id]) } else { selection = selection == [c.id] ? [] : [c.id] }
    }
    func switchTo(_ b: Branch) {
        let locals = Set(snap.branches.filter { !$0.isRemote }.map(\.name))
        run("Cambiando de rama…") { $0.switchTo(b, locals: locals) }
    }
    func newBranch(at c: Commit? = nil) {
        ask("Nueva rama", c.map { "Desde \($0.short) — \($0.subject)" } ?? "Desde \(snap.branch ?? "HEAD")", "Crear") { [weak self] n in
            self?.run("Creando rama…", done: "Estás en «\(n)».") { $0.createBranch(n, at: c?.id) }
        }
    }
    func detach(_ c: Commit) {
        confirm("¿Ir a \(c.short)?", "HEAD quedará fuera de cualquier rama. Crea una si vas a hacer commits.", "Ir al commit") { [weak self] in self?.run("Cambiando…") { $0.detach(at: c.id) } }
    }
    func cherryPick(_ c: [Commit]) {
        guard !c.isEmpty else { return }
        run("Cherry-pick…", done: c.count == 1 ? "Aplicado \(c[0].short)." : "\(c.count) commits aplicados.", { $0.cherryPick(c) }) { [weak self] r in
            if r.ok { self?.selection = [] } else { self?.showConflicts() }
        }
    }
    func revert(_ c: [Commit]) {
        confirm(c.count == 1 ? "¿Revertir \(c[0].short)?" : "¿Revertir \(c.count) commits?", "Se crearán commits nuevos que deshacen los cambios.", "Revertir") { [weak self] in
            self?.run("Revirtiendo…", { $0.revert(c) }) { r in if !r.ok { self?.showConflicts() } }
        }
    }
    func rebase() {
        guard let b = snap.base else { return }
        confirm("¿Rebase sobre \(b.name)?", "Reescribe los \(b.ahead) commits propios de la rama." + (snap.isPublished ? " Como ya está publicada, después tendrás que forzar el push." : ""), "Rebase") { [weak self] in
            self?.run("Rebase…", done: "Rama al día con \(b.name).", { $0.rebase(onto: b.name) }) { r in if !r.ok { self?.showConflicts() } }
        }
    }
    func mergeBase() {
        guard let b = snap.base else { return }
        run("Fusionando \(b.name)…", done: "\(b.name) fusionada.", { $0.merge(b.name) }) { [weak self] r in if !r.ok { self?.showConflicts() } }
    }
    func resolve(_ step: Repository.Step) {
        guard let op = snap.operation else { return }
        let go = { [weak self] in guard let self else { return }; run("\(op.rawValue) --\(step.rawValue)…") { $0.resolve(op, step) } }
        if step == .abort { confirm("¿Abortar \(op.rawValue)?", "Se perderán las resoluciones de conflictos hechas hasta ahora.", "Abortar", go) } else { go() }
    }
    private func showConflicts() { tab = .changes }

    // MARK: Pull requests

    var host: RemoteHost? { snap.remoteURL.flatMap(RemoteHost.init) }
    var usesGH: Bool { pullRequests && GitHubCLI.path != nil && host?.isGitHub == true }
    var prBase: String { // sin el prefijo del remoto
        guard let b = snap.base?.name else { return "main" }
        if let r = snap.remote, b.hasPrefix(r + "/") { return String(b.dropFirst(r.count + 1)) }
        return b
    }
    func reloadPR() { prKey = ""; loadPR() }
    private func loadPR() {
        guard let repo, isVisible, usesGH, let b = snap.branch, snap.base != nil else { if pr != .unknown { pr = .unknown }; prKey = ""; return }
        let key = repo.root + "|" + b
        guard key != prKey else { return }
        prKey = key; pr = .loading
        // Fuera de la cola de Git: la red no debe retrasar el resto del panel.
        DispatchQueue.global().async { [weak self] in
            let r = Repository.discover(at: repo.root) ?? repo
            r.environment = ["PATH": Command.loginPath]
            let x = GitHubCLI.current(r, branch: b)
            DispatchQueue.main.async {
                guard let self, self.prKey == key else { return }
                switch x { case .none: self.pr = .none; case .found(let p): self.pr = .found(p); case .failed(let m): self.pr = .failed(m) }
            }
        }
    }
    /// Propone título y descripción a partir de los commits propios.
    func fillPR() {
        let own = snap.commits.filter { snap.own.contains($0.id) }
        if prTitle.isEmpty { prTitle = own.count == 1 ? own[0].subject : (snap.branch ?? "").split(separator: "/").last.map { $0.replacingOccurrences(of: "-", with: " ") } ?? "" }
        if prBody.isEmpty, own.count > 1 { prBody = own.reversed().map { "- \($0.subject)" }.joined(separator: "\n") }
    }
    func createPR() {
        guard let b = snap.branch, !prTitle.trimmingCharacters(in: .whitespaces).isEmpty else { return }
        let base = prBase, title = prTitle, body = prBody, draft = prDraft
        confirm("¿Crear la PR en \(host?.path ?? "GitHub")?", "Se publicará «\(b)» y se abrirá una PR\(draft ? " en borrador" : "") hacia «\(base)».", "Crear PR") { [weak self] in
            self?.run("Creando PR…", done: "PR creada.", { r in
                guard let s = r.snapshot(limit: 1) else { return CommandResult(status: 1, out: Data(), err: "No se pudo leer el repositorio.") }
                let p = r.push(s)
                return p.ok ? GitHubCLI.create(r, branch: b, base: base, title: title, body: body, draft: draft) : p
            }) { r in
                if r.ok { self?.prTitle = ""; self?.prBody = "" }
                self?.reloadPR()
            }
        }
    }
    var webPR: URL? { snap.branch.flatMap { host?.newRequestURL(branch: $0, base: prBase) } }
    func openWeb(_ u: URL?) { if let u, u.scheme == "https" { NSWorkspace.shared.open(u) } }

    // MARK: Diálogos

    /// La prueba de humo responde por sí misma a las confirmaciones.
    static var autoAnswer: String?
    private func confirm(_ title: String, _ text: String, _ button: String, _ go: @escaping () -> Void) {
        if Self.autoAnswer != nil { go(); return }
        guard let window else { return }
        let a = NSAlert(); a.messageText = title; a.informativeText = text
        a.addButton(withTitle: button); a.addButton(withTitle: "Cancelar")
        a.beginSheetModal(for: window) { if $0 == .alertFirstButtonReturn { go() } }
    }
    private func ask(_ title: String, _ text: String, _ button: String, _ go: @escaping (String) -> Void) {
        if let s = Self.autoAnswer { go(s); return }
        guard let window else { return }
        let a = NSAlert(); a.messageText = title; a.informativeText = text
        let f = NSTextField(frame: NSRect(x: 0, y: 0, width: 260, height: 24)); f.setAccessibilityLabel(title)
        a.accessoryView = f; a.addButton(withTitle: button); a.addButton(withTitle: "Cancelar")
        a.window.initialFirstResponder = f
        a.beginSheetModal(for: window) {
            let s = f.stringValue.trimmingCharacters(in: .whitespaces)
            if $0 == .alertFirstButtonReturn, !s.isEmpty { go(s) }
        }
    }
    func showDiff(_ c: FileChange, staged: Bool) { showText(c.path) { $0.diff(c, staged: staged) } }
    func showCommit(_ c: Commit) { showText("\(c.short) — \(c.subject)") { $0.show(c.id) } }
    private func showText(_ title: String, _ body: @escaping (Repository) -> String) {
        guard let repo else { return }
        queue.async { [weak self] in
            let t = body(repo)
            DispatchQueue.main.async { if let w = self?.window { DiffSheet.show(title, t, on: w) } }
        }
    }
    func copy(_ s: String) { TerminalView.pasteboard.clearContents(); TerminalView.pasteboard.setString(s, forType: .string) }
}

/// Avisa cuando cambia algo dentro de unas carpetas (FSEvents).
private final class Watcher {
    private var stream: FSEventStreamRef?
    private let changed: () -> Void
    init(paths: [String], _ changed: @escaping () -> Void) {
        self.changed = changed
        var ctx = FSEventStreamContext(version: 0, info: Unmanaged.passUnretained(self).toOpaque(), retain: nil, release: nil, copyDescription: nil)
        stream = FSEventStreamCreate(nil, { _, info, _, _, _, _ in Unmanaged<Watcher>.fromOpaque(info!).takeUnretainedValue().changed() }, &ctx,
                                     paths as CFArray, FSEventStreamEventId(kFSEventStreamEventIdSinceNow), 0.3, FSEventStreamCreateFlags(kFSEventStreamCreateFlagNone))
        if let stream { FSEventStreamSetDispatchQueue(stream, .main); FSEventStreamStart(stream) }
    }
    deinit { if let stream { FSEventStreamStop(stream); FSEventStreamInvalidate(stream); FSEventStreamRelease(stream) } }
}

/// Diff coloreado en una hoja sobre la ventana.
enum DiffSheet {
    static func attributed(_ text: String) -> NSAttributedString {
        let font = NSFont.monospacedSystemFont(ofSize: 12, weight: .regular), out = NSMutableAttributedString()
        let lines = text.split(separator: "\n", omittingEmptySubsequences: false)
        for l in lines.prefix(8000) {
            var a: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: NSColor.labelColor]
            if l.hasPrefix("+++") || l.hasPrefix("---") || l.hasPrefix("diff ") || l.hasPrefix("index ") { a[.foregroundColor] = NSColor.secondaryLabelColor }
            else if l.hasPrefix("+") { a[.foregroundColor] = NSColor.systemGreen; a[.backgroundColor] = NSColor.systemGreen.withAlphaComponent(0.1) }
            else if l.hasPrefix("-") { a[.foregroundColor] = NSColor.systemRed; a[.backgroundColor] = NSColor.systemRed.withAlphaComponent(0.1) }
            else if l.hasPrefix("@@") { a[.foregroundColor] = NSColor.systemTeal }
            out.append(NSAttributedString(string: l + "\n", attributes: a))
        }
        if lines.count > 8000 { out.append(NSAttributedString(string: "… diff recortado (\(lines.count) líneas)", attributes: [.font: font, .foregroundColor: NSColor.secondaryLabelColor])) }
        return out
    }
    static func show(_ title: String, _ text: String, on parent: NSWindow) {
        guard parent.attachedSheet == nil else { return }
        let size = NSSize(width: min(900, max(480, parent.frame.width - 80)), height: min(700, max(300, parent.frame.height - 80)))
        let w = NSWindow(contentRect: NSRect(origin: .zero, size: size), styleMask: [.titled, .resizable], backing: .buffered, defer: false)
        w.isReleasedWhenClosed = false
        let v = NSView(frame: NSRect(origin: .zero, size: size))
        let label = NSTextField(labelWithString: title)
        label.font = .boldSystemFont(ofSize: 13); label.lineBreakMode = .byTruncatingMiddle
        label.frame = NSRect(x: 16, y: size.height - 32, width: size.width - 32, height: 18); label.autoresizingMask = [.width, .minYMargin]
        let scroll = NSTextView.scrollableTextView()
        scroll.frame = NSRect(x: 0, y: 48, width: size.width, height: size.height - 88); scroll.autoresizingMask = [.width, .height]
        if let t = scroll.documentView as? NSTextView {
            t.isEditable = false; t.textContainerInset = NSSize(width: 12, height: 8)
            t.textStorage?.setAttributedString(attributed(text.isEmpty ? "Sin diferencias de texto." : text))
        }
        let close = NSButton(title: "Cerrar", target: nil, action: #selector(NSWindow.antEndSheet))
        close.target = w; close.keyEquivalent = "\u{1b}"; close.frame = NSRect(x: size.width - 106, y: 9, width: 90, height: 30); close.autoresizingMask = .minXMargin
        v.addSubview(label); v.addSubview(scroll); v.addSubview(close); w.contentView = v
        parent.beginSheet(w)
    }
}
extension NSWindow { @objc func antEndSheet() { sheetParent?.endSheet(self) } }
