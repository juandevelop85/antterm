import AppKit
import TerminalCore

/// Contenedor que coloca los paneles según el `SplitTree` y permite arrastrar divisores.
final class SplitContainer: NSView {
    var tree: SplitTree<ObjectIdentifier>? { didSet { needsLayout = true; needsDisplay = true } }
    var zoomed: ObjectIdentifier? { didSet { needsLayout = true } }
    var dividerColor = NSColor.separatorColor { didSet { needsDisplay = true } }
    private var dragging: SplitTree<ObjectIdentifier>.Divider?

    override var isFlipped: Bool { true }
    override var mouseDownCanMoveWindow: Bool { false }
    override func layout() {
        super.layout()
        guard let tree else { return }
        let l = tree.layout(in: bounds)
        for v in subviews {
            let id = ObjectIdentifier(v)
            v.isHidden = zoomed != nil && zoomed != id
            if let z = zoomed { if z == id { v.frame = bounds } } else if let f = l.panes[id], v.frame != f { v.frame = f }
        }
        window?.invalidateCursorRects(for: self)
    }
    override func draw(_ r: NSRect) {
        guard zoomed == nil else { return }
        dividerColor.setFill()
        tree?.layout(in: bounds).dividers.forEach { $0.rect.fill() }
    }
    private func divider(at p: NSPoint) -> SplitTree<ObjectIdentifier>.Divider? {
        zoomed != nil ? nil : tree?.layout(in: bounds).dividers.first { $0.rect.insetBy(dx: $0.axis == .horizontal ? -3 : 0, dy: $0.axis == .vertical ? -3 : 0).contains(p) }
    }
    override func hitTest(_ point: NSPoint) -> NSView? {
        let p = superview.map { convert(point, from: $0) } ?? point
        return bounds.contains(p) && divider(at: p) != nil ? self : super.hitTest(point)
    }
    override func mouseDown(with e: NSEvent) { dragging = divider(at: convert(e.locationInWindow, from: nil)) }
    override func mouseDragged(with e: NSEvent) {
        guard let d = dragging else { return }
        let p = convert(e.locationInWindow, from: nil)
        tree = tree?.settingRatio(d.key, d.axis == .horizontal ? (p.x - d.parent.minX) / d.parent.width : (p.y - d.parent.minY) / d.parent.height)
    }
    override func mouseUp(with e: NSEvent) { dragging = nil }
    override func resetCursorRects() {
        guard zoomed == nil else { return }
        for d in tree?.layout(in: bounds).dividers ?? [] {
            addCursorRect(d.rect.insetBy(dx: d.axis == .horizontal ? -3 : 0, dy: d.axis == .vertical ? -3 : 0), cursor: d.axis == .horizontal ? .resizeLeftRight : .resizeUpDown)
        }
    }
}

/// Una pestaña (en macOS, cada pestaña nativa es una ventana).
final class TerminalWindowController: NSWindowController, NSWindowDelegate, TerminalViewDelegate {
    let container = SplitContainer()
    let root: SidebarLayout
    let git: GitPanelModel
    private(set) var panes: [TerminalView] = []
    private(set) weak var active: TerminalView?
    private var closing = false

    init(config: Config, directory: String?, fontSize: Double? = nil) throws {
        let first = try TerminalView(config: config, directory: directory, fontSize: fontSize)
        let w = NSWindow(contentRect: NSRect(origin: .zero, size: first.contentSize(cols: config.windowCols, rows: config.windowRows)),
                         styleMask: [.titled, .closable, .miniaturizable, .resizable], backing: .buffered, defer: false)
        git = GitPanelModel(pullRequests: config.gitPullRequests)
        root = SidebarLayout(main: container, side: GitPanelHost(model: git), width: config.gitPanelWidth)
        super.init(window: w)
        git.window = w
        git.focusTerminal = { [weak self] in self?.focus(self?.active) }
        git.repositoryChanged = { [weak self] in self?.updatePanel() }
        w.delegate = self
        w.isRestorable = false // no guarda estado fuera del proyecto
        w.isReleasedWhenClosed = false
        w.tabbingIdentifier = "antTerm"
        w.titlebarAppearsTransparent = true
        w.contentMinSize = NSSize(width: 160, height: 60)
        w.contentView = root
        add(first); container.tree = .leaf(ObjectIdentifier(first))
        active = first
        w.initialFirstResponder = first
        restyle()
        w.center()
    }
    required init?(coder: NSCoder) { fatalError() }

    private func add(_ v: TerminalView) { v.delegate = self; panes.append(v); container.addSubview(v) }
    private func pane(_ id: ObjectIdentifier?) -> TerminalView? { panes.first { ObjectIdentifier($0) == id } }

    func focus(_ v: TerminalView?) { if let v { active = v; window?.makeFirstResponder(v) } }

    private func restyle() {
        guard let w = window, let v = active else { return }
        let c = v.backgroundColor, dark = luminance(c) < 0.5
        w.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
        let color = NSColor(srgbRed: CGFloat(c >> 16 & 0xFF) / 255, green: CGFloat(c >> 8 & 0xFF) / 255, blue: CGFloat(c & 0xFF) / 255, alpha: 1)
        let o = v.config.backgroundOpacity
        w.isOpaque = o >= 1
        w.backgroundColor = o >= 1 ? color : color.withAlphaComponent(max(o, 0.01))
        container.dividerColor = color.blended(withFraction: 0.25, of: dark ? .white : .black) ?? .separatorColor
        root.dividerColor = container.dividerColor
        let side = color.blended(withFraction: 0.05, of: dark ? .white : .black) ?? color
        if git.background != side { git.background = side }
    }

    // MARK: Panel Git

    /// nil: según la configuración; si el usuario usa el atajo, manda su elección.
    private var panelChoice: Bool?
    private func updatePanel() {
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
    private func redrawAll() { panes.forEach { $0.scheduleFrame() } }

    func close(_ v: TerminalView) {
        guard let i = panes.firstIndex(where: { $0 === v }) else { return }
        if panes.count == 1 { closing = true; window?.close(); return }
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

    private func confirm(_ busy: [TerminalView], _ go: @escaping () -> Void) {
        guard let w = window, let v = busy.first(where: { $0.config.confirmClose }) else { go(); return }
        let a = NSAlert()
        a.messageText = "¿Cerrar?"
        a.informativeText = "«\(v.session.foregroundName ?? "Un proceso")» sigue en ejecución y se terminará."
        a.addButton(withTitle: "Cerrar"); a.addButton(withTitle: "Cancelar")
        a.beginSheetModal(for: w) { if $0 == .alertFirstButtonReturn { go() } }
    }
    var busyPanes: [TerminalView] { panes.filter { !$0.hasExited && $0.session.isBusy } }

    // MARK: Acciones

    func perform(_ action: String) {
        let parts = action.split(separator: ":", maxSplits: 1, omittingEmptySubsequences: false).map(String.init)
        let name = parts[0], arg = parts.count > 1 ? parts[1] : ""
        if active?.perform(name, arg) == true { return }
        let group = window?.tabGroup?.windows ?? window.map { [$0] } ?? []
        func select(_ i: Int) { if group.indices.contains(i) { group[i].makeKeyAndOrderFront(nil) } }
        let current = group.firstIndex { $0 === window } ?? 0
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
        case "close_surface": if let v = active { confirm(busyPanes.filter { $0 === v }) { [weak self] in self?.close(v) } }
        case "close_tab": window?.performClose(nil)
        case "close_window": for w in group { w.performClose(nil) }
        case "next_tab": select((current + 1) % max(1, group.count))
        case "previous_tab": select((current + group.count - 1) % max(1, group.count))
        case "last_tab": select(group.count - 1)
        case "goto_tab": select((Int(arg) ?? 1) - 1)
        case "toggle_fullscreen": window?.toggleFullScreen(nil)
        default: break
        }
    }
    @objc override func newWindowForTab(_ sender: Any?) { AppDelegate.shared.perform("new_tab") }

    // MARK: Delegados

    func terminal(_ v: TerminalView, perform action: String) { active = v; AppDelegate.shared.perform(action, from: self) }
    func terminalFocused(_ v: TerminalView) { if panes.contains(where: { $0 === v }) { active = v; updateTitle(); restyle(); redrawAll(); followDirectory() } }
    func terminalExited(_ v: TerminalView) { close(v) }
    func terminalChanged(_ v: TerminalView) { if v === active { updateTitle(); restyle(); followDirectory() } }
    private func updateTitle() {
        guard let v = active else { return }
        var t = v.oscTitle
        if t.isEmpty {
            let dir = v.session.workingDirectory.map { ($0 as NSString).abbreviatingWithTildeInPath }
            t = [v.session.foregroundName, dir].compactMap { $0 }.joined(separator: " — ")
        }
        if t.isEmpty { t = "antTerm" }
        if window?.title != t { window?.title = t }
    }
    func windowDidResize(_ n: Notification) { updatePanel() }
    func windowDidBecomeKey(_ n: Notification) { git.refresh(); panes.forEach { $0.focusChanged() } }
    func windowDidResignKey(_ n: Notification) { panes.forEach { $0.focusChanged() } }
    func windowDidChangeOcclusionState(_ n: Notification) { redrawAll() }
    func windowShouldClose(_ w: NSWindow) -> Bool {
        if closing || busyPanes.isEmpty { return true }
        confirm(busyPanes) { [weak self] in self?.closing = true; self?.window?.close() }
        return false
    }
    func windowWillClose(_ n: Notification) {
        git.close()
        panes.forEach { $0.shutdown() }
        AppDelegate.shared.remove(self)
    }
}
