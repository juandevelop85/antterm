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

extension NSColor {
    convenience init(rgb c: UInt32) { self.init(srgbRed: CGFloat(c >> 16 & 0xFF) / 255, green: CGFloat(c >> 8 & 0xFF) / 255, blue: CGFloat(c & 0xFF) / 255, alpha: 1) }
}

/// Una ventana con sus pestañas.
final class TerminalWindowController: NSWindowController, NSWindowDelegate {
    private(set) var tabs: [TerminalTab] = []
    private(set) var current: TerminalTab
    let bar = TabBar()
    let content: TabLayout
    private var closing = false

    init(tabs first: [TerminalTab], config: Config) {
        current = first.last!
        content = TabLayout(bar: bar, position: TabPosition(rawValue: config.tabPosition) ?? .top, width: config.tabBarWidth)
        let w = NSWindow(contentRect: .zero, styleMask: [.titled, .closable, .miniaturizable, .resizable], backing: .buffered, defer: false)
        super.init(window: w)
        w.delegate = self
        w.isRestorable = false // no guarda estado fuera del proyecto
        w.isReleasedWhenClosed = false
        w.tabbingMode = .disallowed
        w.titlebarAppearsTransparent = true
        w.contentMinSize = NSSize(width: 160, height: 60)
        bar.owner = self
        for t in first { adopt(t); tabs.append(t) }
        content.needsBar = bar.isNeeded
        let size = current.active!.contentSize(cols: config.windowCols, rows: config.windowRows), extra = content.barSize
        w.setContentSize(NSSize(width: size.width + extra.width, height: size.height + extra.height))
        w.contentView = content
        w.initialFirstResponder = current.active
        show(current)
        w.center()
    }
    required init?(coder: NSCoder) { fatalError() }

    // MARK: Pestañas

    private func adopt(_ t: TerminalTab) { t.owner = self; content.pages.addSubview(t.root) }
    private func show(_ t: TerminalTab) {
        let old = current
        current = t
        content.current = t.root
        t.isShown = true
        content.layoutSubtreeIfNeeded()
        t.updatePanel()
        if bar.renaming == nil { t.focus(t.active) } // si no, lo escrito acabaría en el shell
        if old !== t { old.isShown = false }
        t.restyle()
        window?.title = t.title
        refreshBar()
        if bar.renaming == nil { bar.reveal(t) }
    }
    private func refreshBar() {
        bar.reload()
        content.needsBar = bar.isNeeded
    }
    /// Detrás de la actual, y siempre después de las fijadas.
    func insert(_ t: TerminalTab) {
        bar.endRename(save: true)
        adopt(t)
        let at = Tabs.place(tabs.map(\.pinned) + [t.pinned], from: tabs.count, to: (tabs.firstIndex { $0 === current } ?? tabs.count) + 1)
        tabs.insert(t, at: at)
        show(t)
    }
    func select(_ t: TerminalTab) { if t !== current, tabs.contains(where: { $0 === t }) { bar.endRename(save: true); show(t) } }
    func move(_ t: TerminalTab, to: Int) {
        guard let from = tabs.firstIndex(where: { $0 === t }) else { return }
        let at = Tabs.place(tabs.map(\.pinned), from: from, to: to)
        guard at != from else { return }
        tabs.remove(at: from); tabs.insert(t, at: at)
        changed()
    }
    func setPinned(_ t: TerminalTab, _ on: Bool) {
        guard t.pinned != on, let from = tabs.firstIndex(where: { $0 === t }) else { return }
        t.pinned = on
        move(t, to: from)
        changed()
    }
    func setColor(_ t: TerminalTab, _ c: TabColor?) { t.color = c; changed() }
    func rename(_ t: TerminalTab, _ s: String) { t.name = Tabs.cleanName(s); changed() }
    private func changed() { refreshBar(); AppDelegate.shared.tabsChanged() }

    /// Cierra la pestaña sin preguntar. Si estaba fijada, se olvida, salvo que `keep` la deje para la próxima vez.
    func remove(_ t: TerminalTab, keep: Bool = false) {
        guard let i = tabs.firstIndex(where: { $0 === t }) else { return }
        if bar.renaming === t { bar.endRename(save: false) }
        tabs.remove(at: i)
        if keep, t.pinned { AppDelegate.shared.park(t.saved) }
        t.shutdown()
        if tabs.isEmpty { closing = true; window?.close(); return }
        if t === current { show(tabs[min(i, tabs.count - 1)]) }
        t.root.removeFromSuperview()
        changed()
    }
    /// Una fijada pregunta siempre; las demás, si algo sigue en marcha.
    func requestClose(_ t: TerminalTab) {
        let busy = t.busyPanes.first { $0.config.confirmClose }
        guard t.pinned || busy != nil else { remove(t); return }
        ask(t.pinned ? "¿Cerrar la pestaña fijada «\(t.title)»?" : "¿Cerrar?",
            [t.pinned ? "Dejará de abrirse al iniciar antTerm." : nil, busy.map(Self.running)].compactMap { $0 }.joined(separator: "\n")) { [weak self] in self?.remove(t) }
    }
    private static func running(_ v: TerminalView) -> String { "«\(v.session.foregroundName ?? "Un proceso")» sigue en ejecución y se terminará." }
    func confirm(_ busy: [TerminalView], _ go: @escaping () -> Void) {
        guard let v = busy.first(where: { $0.config.confirmClose }) else { go(); return }
        ask("¿Cerrar?", Self.running(v), go)
    }
    private func ask(_ title: String, _ text: String, _ go: @escaping () -> Void) {
        guard let w = window else { return }
        let a = NSAlert()
        a.messageText = title; a.informativeText = text
        a.addButton(withTitle: "Cerrar"); a.addButton(withTitle: "Cancelar")
        a.beginSheetModal(for: w) { if $0 == .alertFirstButtonReturn { go() } }
    }
    var busyPanes: [TerminalView] { tabs.flatMap(\.busyPanes) }

    // MARK: Aspecto

    func restyle(_ t: TerminalTab) {
        guard t === current, let w = window, let v = t.active else { return }
        let look = NSAppearance.Name(rawValue: t.isDark ? NSAppearance.Name.darkAqua.rawValue : NSAppearance.Name.aqua.rawValue)
        if w.appearance?.name != look { w.appearance = NSAppearance(named: look) }
        let o = v.config.backgroundOpacity
        w.isOpaque = o >= 1
        w.backgroundColor = o >= 1 ? t.background : t.background.withAlphaComponent(max(o, 0.01))
        content.dividerColor = t.container.dividerColor
        bar.setStyle(background: t.shade(0.05), selected: t.shade(0.16), theme: v.theme)
    }
    func titleChanged(_ t: TerminalTab) {
        if t === current, window?.title != t.title { window?.title = t.title }
        bar.reload()
    }
    /// Posición y ancho nuevos; el ancho arrastrado se respeta si la configuración no lo cambia.
    func apply(_ c: Config, old: Config) {
        if c.tabBarWidth != old.tabBarWidth { content.width = c.tabBarWidth }
        content.position = TabPosition(rawValue: c.tabPosition) ?? .top
        refreshBar()
        content.layoutSubtreeIfNeeded()
        current.updatePanel()
    }

    // MARK: Acciones

    func perform(_ action: String, in t: TerminalTab) {
        let parts = action.split(separator: ":", maxSplits: 1, omittingEmptySubsequences: false).map(String.init)
        let name = parts[0], arg = parts.count > 1 ? parts[1] : ""
        if t.active?.perform(name, arg) == true { return }
        func go(_ i: Int) { if tabs.indices.contains(i) { select(tabs[i]) } }
        let at = tabs.firstIndex { $0 === current } ?? 0
        switch name {
        case "close_tab": requestClose(t)
        case "close_window": window?.performClose(nil)
        case "next_tab": go((at + 1) % max(1, tabs.count))
        case "previous_tab": go((at + tabs.count - 1) % max(1, tabs.count))
        case "last_tab": go(tabs.count - 1)
        case "goto_tab": go((Int(arg) ?? 1) - 1)
        case "rename_tab": bar.beginRename(t)
        case "toggle_tab_pin": setPinned(t, !t.pinned)
        case "tab_color": if let c = TabColor(arg) { setColor(t, c) } else if arg == "none" { setColor(t, nil) }
        case "toggle_fullscreen": window?.toggleFullScreen(nil)
        default: t.perform(name, arg)
        }
    }

    // MARK: Ventana

    func windowDidResize(_ n: Notification) { content.layoutSubtreeIfNeeded(); current.updatePanel() }
    func windowDidBecomeKey(_ n: Notification) { current.git.refresh(); current.panes.forEach { $0.focusChanged() } }
    func windowDidResignKey(_ n: Notification) { current.panes.forEach { $0.focusChanged() } }
    func windowDidChangeOcclusionState(_ n: Notification) { current.redrawAll() }
    func windowShouldClose(_ w: NSWindow) -> Bool {
        if closing || busyPanes.isEmpty { return true }
        confirm(busyPanes) { [weak self] in self?.closing = true; self?.window?.close() }
        return false
    }
    func windowWillClose(_ n: Notification) {
        bar.endRename(save: true)
        AppDelegate.shared.closing(self) // recuerda las fijadas antes de cerrar sus shells
        tabs.forEach { $0.shutdown() }
    }
}
