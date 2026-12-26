import AppKit
import TerminalCore

/// Una pestaña: sus paneles, su panel Git y cómo se presenta en la barra.
final class TerminalTab: TerminalViewDelegate {
    let container = SplitContainer()
    let root: SidebarLayout
    let git: GitPanelModel
    private(set) var panes: [TerminalView] = []
    private(set) weak var active: TerminalView?
    weak var owner: TerminalWindowController? { didSet { git.window = window } }
    var window: NSWindow? { owner?.window }

    /// nil: título automático.
    var name: String? { didSet { showTitle() } }
    var color: TabColor?
    var pinned = false
    private(set) var automaticTitle = "antTerm"
    var title: String { name ?? automaticTitle }
    private var lastDirectory: String?
    /// La carpeta de una fijada que ahora no existe (un disco sin montar): se conserva mientras el shell no vaya a otra.
    var missing: String?
    /// Lo que hace falta para volver a abrirla otro día.
    var saved: SavedTab {
        if let d = active?.session.workingDirectory {
            lastDirectory = d
            if missing != nil, Tabs.moved(d, configured: active?.config.workingDirectory) { missing = nil }
        }
        return SavedTab(name: name, color: color, directory: missing ?? lastDirectory)
    }

    init(config: Config, directory: String?, fontSize: Double? = nil) throws {
        let first = try TerminalView(config: config, directory: directory, fontSize: fontSize)
        git = GitPanelModel(pullRequests: config.gitPullRequests)
        root = SidebarLayout(main: container, side: GitPanelHost(model: git), width: config.gitPanelWidth)
        lastDirectory = directory
        git.focusTerminal = { [weak self] in self?.focus(self?.active) }
        git.repositoryChanged = { [weak self] in self?.updatePanel() }
        root.isHidden = true
        add(first); container.tree = .leaf(ObjectIdentifier(first))
        active = first
        restyle()
    }

    /// Solo la pestaña elegida se ve, se dibuja y lee su repositorio.
    var isShown = false {
        didSet {
            root.isHidden = !isShown
            if isShown { updatePanel() }
            git.isVisible = isShown && root.isSideVisible
        }
    }
    func shutdown() { git.close(); panes.forEach { $0.shutdown() } }

    private func add(_ v: TerminalView) { v.delegate = self; panes.append(v); container.addSubview(v) }
    private func pane(_ id: ObjectIdentifier?) -> TerminalView? { panes.first { ObjectIdentifier($0) == id } }

    func focus(_ v: TerminalView?) { if let v { active = v; window?.makeFirstResponder(v) } }

    /// Fondo del panel activo; con él se colorean la ventana y las barras.
    private(set) var background = NSColor.black
    private(set) var isDark = true
    func shade(_ f: CGFloat) -> NSColor { background.blended(withFraction: f, of: isDark ? .white : .black) ?? background }
    func restyle() {
        guard let v = active else { return }
        let c = v.backgroundColor
        isDark = luminance(c) < 0.5
        background = NSColor(rgb: c)
        container.dividerColor = shade(0.25)
        root.dividerColor = container.dividerColor
        let side = shade(0.05)
        if git.background != side { git.background = side }
        owner?.restyle(self)
    }

    // MARK: Panel Git

    /// nil: según la configuración; si el usuario usa el atajo, manda su elección.
    private var panelChoice: Bool?
    func updatePanel() {
        guard isShown else { return }
        let auto = active?.config.gitPanel == "auto" && git.repo != nil && root.bounds.width >= 700
        let show = panelChoice ?? auto
        guard root.isSideVisible != show else { return }
        if !show, let r = window?.firstResponder as? NSView, r.isDescendant(of: root.side) { focus(active) }
        root.isSideVisible = show
        git.isVisible = show
    }
    private func followDirectory() { git.follow(active?.session.workingDirectory) }

    // MARK: Paneles

    func split(_ d: Direction) {
        guard let v = active, let tree = container.tree else { return }
        container.zoomed = nil
        do {
            let n = try TerminalView(config: v.config, directory: v.session.workingDirectory, fontSize: v.currentFontSize)
            add(n)
            container.tree = tree.splitting(ObjectIdentifier(v), with: ObjectIdentifier(n), toward: d)
            container.layoutSubtreeIfNeeded()
            focus(n)
        } catch { NSAlert(error: error).runModal() }
        redrawAll()
    }
    func redrawAll() { panes.forEach { $0.scheduleFrame() } }

    func close(_ v: TerminalView, keep: Bool = false) {
        guard let i = panes.firstIndex(where: { $0 === v }) else { return }
        if panes.count == 1 { owner?.remove(self, keep: keep); return }
        let order = container.tree?.leaves ?? []
        let at = order.firstIndex(of: ObjectIdentifier(v)) ?? 0
        let wasActive = active === v
        panes.remove(at: i); v.shutdown(); v.removeFromSuperview()
        container.zoomed = nil
        container.tree = container.tree?.removing(ObjectIdentifier(v))
        container.layoutSubtreeIfNeeded()
        if wasActive { focus(pane(container.tree?.leaves[max(0, at - 1)])) }
        redrawAll()
    }

    var busyPanes: [TerminalView] { panes.filter { !$0.hasExited && $0.session.isBusy } }

    // MARK: Acciones

    func perform(_ name: String, _ arg: String) {
        switch name {
        case "new_split":
            split(Direction(rawValue: arg) ?? ((active?.bounds.width ?? 0) > (active?.bounds.height ?? 0) ? .right : .down))
        case "goto_split":
            guard let v = active, let tree = container.tree, panes.count > 1 else { return }
            container.zoomed = nil
            if let d = Direction(rawValue: arg) { focus(pane(tree.neighbor(of: ObjectIdentifier(v), d, in: container.bounds))) } else {
                let l = tree.leaves, i = l.firstIndex(of: ObjectIdentifier(v)) ?? 0
                focus(pane(l[(i + (arg == "previous" ? l.count - 1 : 1)) % l.count]))
            }
        case "resize_split":
            let p = arg.split(separator: ",")
            guard let v = active, p.count == 2, let d = Direction(rawValue: String(p[0])), let px = Double(p[1]) else { return }
            container.tree = container.tree?.resizing(ObjectIdentifier(v), d, by: px, in: container.bounds)
        case "toggle_git_panel":
            panelChoice = !root.isSideVisible
            followDirectory(); updatePanel()
        case "equalize_splits": container.tree = container.tree?.equalized()
        case "toggle_split_zoom":
            guard let v = active, panes.count > 1 else { return }
            container.zoomed = container.zoomed == nil ? ObjectIdentifier(v) : nil
            container.needsDisplay = true
        case "close_surface":
            guard let v = active else { return }
            if panes.count == 1 { owner?.requestClose(self) } else { owner?.confirm(busyPanes.filter { $0 === v }) { [weak self] in self?.close(v) } }
        default: break
        }
    }

    // MARK: Delegados

    func terminal(_ v: TerminalView, perform action: String) { active = v; AppDelegate.shared.perform(action, from: self) }
    func terminalFocused(_ v: TerminalView) { if panes.contains(where: { $0 === v }) { active = v; updateTitle(); restyle(); redrawAll(); followDirectory() } }
    func terminalExited(_ v: TerminalView) { close(v, keep: v.failedToStart) }
    func terminalChanged(_ v: TerminalView) { if v === active { updateTitle(); restyle(); followDirectory() } }
    private func updateTitle() {
        guard let v = active else { return }
        var t = v.oscTitle
        if t.isEmpty {
            let dir = v.session.workingDirectory.map { ($0 as NSString).abbreviatingWithTildeInPath }
            t = [v.session.foregroundName, dir].compactMap { $0 }.joined(separator: " — ")
        }
        if t.isEmpty { t = "antTerm" }
        if automaticTitle != t { automaticTitle = t; showTitle() }
        if pinned { AppDelegate.shared.tabsChanged() } // la carpeta se recuerda
    }
    private func showTitle() { owner?.titleChanged(self) }
}
