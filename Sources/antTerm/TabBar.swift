import AppKit
import TerminalCore

enum TabPosition: String { case top, left, right }

/// Coloca la barra y las pestañas. El borde de una barra vertical se puede arrastrar.
final class TabLayout: NSView {
    let bar: TabBar, pages = NSView()
    /// La vista de la pestaña elegida; las demás se colocan al elegirlas.
    var current: NSView? { didSet { needsLayout = true } }
    var position: TabPosition { didSet { bar.position = position; needsLayout = true; needsDisplay = true } }
    var width: CGFloat { didSet { needsLayout = true; needsDisplay = true } }
    var needsBar = false { didSet { if needsBar != oldValue { bar.isHidden = !needsBar; needsLayout = true; needsDisplay = true } } }
    var dividerColor = NSColor.separatorColor { didSet { if dividerColor != oldValue { needsDisplay = true } } }
    private var dragging = false

    init(bar: TabBar, position: TabPosition, width: CGFloat) {
        self.bar = bar; self.position = position; self.width = width
        super.init(frame: .zero)
        bar.position = position
        addSubview(pages); addSubview(bar)
    }
    required init?(coder: NSCoder) { fatalError() }
    override var isFlipped: Bool { true }

    /// Lo que ocupa la barra, con su línea; el terminal conserva al menos 160 puntos.
    var barSize: NSSize {
        if !needsBar { return .zero }
        if position == .top { return NSSize(width: 0, height: TabBar.row + 1) }
        let w = min(max(width, 120), 400)
        return NSSize(width: (bounds.width > 0 ? max(0, min(w, bounds.width - 161)) : w) + 1, height: 0)
    }
    override func layout() {
        super.layout()
        let s = barSize, b = bounds
        bar.isHidden = !needsBar
        switch position {
        case .top:
            bar.frame = NSRect(x: 0, y: 0, width: b.width, height: max(0, s.height - 1))
            pages.frame = NSRect(x: 0, y: s.height, width: b.width, height: max(0, b.height - s.height))
        case .left:
            bar.frame = NSRect(x: 0, y: 0, width: max(0, s.width - 1), height: b.height)
            pages.frame = NSRect(x: s.width, y: 0, width: max(0, b.width - s.width), height: b.height)
        case .right:
            bar.frame = NSRect(x: b.width - max(0, s.width - 1), y: 0, width: max(0, s.width - 1), height: b.height)
            pages.frame = NSRect(x: 0, y: 0, width: max(0, b.width - s.width), height: b.height)
        }
        if let c = current, c.frame != pages.bounds { c.frame = pages.bounds }
        window?.invalidateCursorRects(for: self)
    }
    override func draw(_ r: NSRect) {
        guard needsBar else { return }
        dividerColor.setFill()
        switch position {
        case .top: NSRect(x: 0, y: bar.frame.maxY, width: bounds.width, height: 1).fill()
        case .left: NSRect(x: bar.frame.maxX, y: 0, width: 1, height: bounds.height).fill()
        case .right: NSRect(x: bar.frame.minX - 1, y: 0, width: 1, height: bounds.height).fill()
        }
    }
    private var handle: NSRect? {
        guard needsBar, position != .top else { return nil }
        return NSRect(x: (position == .left ? bar.frame.maxX : bar.frame.minX) - 3, y: 0, width: 6, height: bounds.height)
    }
    override func hitTest(_ p: NSPoint) -> NSView? {
        let q = superview.map { convert(p, from: $0) } ?? p
        return handle?.contains(q) == true ? self : super.hitTest(p)
    }
    override func mouseDown(with e: NSEvent) { dragging = handle?.contains(convert(e.locationInWindow, from: nil)) == true }
    override func mouseDragged(with e: NSEvent) {
        guard dragging else { return }
        let x = convert(e.locationInWindow, from: nil).x
        width = min(max(position == .left ? x : bounds.width - x, 120), 400)
    }
    override func mouseUp(with e: NSEvent) { dragging = false }
    override func resetCursorRects() { if let h = handle { addCursorRect(h, cursor: .resizeLeftRight) } }
}

/// La barra de pestañas, arriba o en vertical.
final class TabBar: NSView, NSTextFieldDelegate {
    static let row: CGFloat = 30
    weak var owner: TerminalWindowController?
    var position = TabPosition.top { didSet { offset = 0; reload() } }
    private var items: [TabItem] = []
    private let heading = NSTextField(labelWithString: "FIJADAS"), line = NSView(), list = FlippedView()
    private lazy var add: NSButton = {
        let b = NSButton(title: "Nueva pestaña", image: NSImage(systemSymbolName: "plus", accessibilityDescription: nil)!, target: self, action: #selector(newTab))
        b.isBordered = false; b.font = .systemFont(ofSize: 12); b.contentTintColor = .secondaryLabelColor
        b.setAccessibilityLabel("Nueva pestaña"); b.toolTip = "Nueva pestaña"
        return b
    }()
    private var offset: CGFloat = 0, length: CGFloat = 0
    fileprivate var selectedColor = NSColor.selectedControlColor
    private var background = NSColor.windowBackgroundColor
    private(set) var theme = Theme()
    private(set) weak var renaming: TerminalTab?
    private var field: NSTextField?

    override init(frame: NSRect) {
        super.init(frame: frame)
        clipsToBounds = true
        heading.font = .systemFont(ofSize: 10, weight: .semibold); heading.textColor = .secondaryLabelColor
        line.wantsLayer = true
        addSubview(list)
        [heading, line, add].forEach(list.addSubview)
        setAccessibilityElement(true); setAccessibilityRole(.tabGroup); setAccessibilityLabel("Pestañas")
    }
    required init?(coder: NSCoder) { fatalError() }
    override var isFlipped: Bool { true }
    override var mouseDownCanMoveWindow: Bool { position == .top }
    private var vertical: Bool { position != .top }

    /// En vertical, siempre; arriba, solo si dice algo que el título de la ventana no diga.
    var isNeeded: Bool {
        guard let tabs = owner?.tabs else { return false }
        return vertical || tabs.count > 1 || renaming != nil || tabs.contains { $0.pinned || $0.name != nil || $0.color != nil }
    }
    func setStyle(background: NSColor, selected: NSColor, theme: Theme) {
        guard background != self.background || selected != selectedColor || theme != self.theme else { return }
        self.background = background; selectedColor = selected; self.theme = theme
        line.layer?.backgroundColor = selected.cgColor
        needsDisplay = true; items.forEach { $0.needsDisplay = true }
    }
    override func draw(_ r: NSRect) { background.setFill(); bounds.fill() }

    // MARK: Contenido

    func reload() {
        guard let owner else { return }
        let old = items
        items = owner.tabs.map { t in old.first { $0.tab === t } ?? TabItem(t, self) }
        old.filter { o in !items.contains { $0 === o } }.forEach { $0.removeFromSuperview() }
        items.filter { $0.superview == nil }.forEach(list.addSubview)
        items.forEach { $0.update(selected: $0.tab === owner.current, vertical: vertical) }
        needsLayout = true
    }
    override func layout() {
        super.layout()
        let pinned = items.filter { $0.tab?.pinned == true }.count
        heading.isHidden = !vertical || pinned == 0
        line.isHidden = pinned == 0 || pinned == items.count
        var at: CGFloat = 0
        if vertical {
            at = 4
            if pinned > 0 { heading.frame = NSRect(x: 11, y: at + 5, width: max(0, bounds.width - 16), height: 14); at += 22 }
            for (i, v) in items.enumerated() {
                if i == pinned, i > 0 { line.frame = NSRect(x: 8, y: at + 4, width: max(0, bounds.width - 16), height: 1); at += 9 }
                v.frame = NSRect(x: 0, y: at, width: bounds.width, height: Self.row); at += Self.row
            }
            add.imagePosition = .imageLeading; add.alignment = .left
            add.frame = NSRect(x: 10, y: at, width: max(0, bounds.width - 16), height: Self.row); at += Self.row + 4
        } else {
            let w = min(220, max(90, (bounds.width - Self.row) / CGFloat(max(1, items.count)))).rounded(.down)
            for (i, v) in items.enumerated() {
                v.frame = NSRect(x: at, y: 0, width: w, height: Self.row); at += w
                if i + 1 == pinned { line.frame = NSRect(x: at - 1, y: 6, width: 1, height: Self.row - 12) }
            }
            add.imagePosition = .imageOnly; add.alignment = .center
            add.frame = NSRect(x: at, y: 0, width: Self.row, height: Self.row); at += Self.row
        }
        length = at
        placeField()
        scroll(to: offset)
    }
    private func scroll(to o: CGFloat) {
        offset = min(max(0, o), max(0, length - (vertical ? bounds.height : bounds.width)))
        list.frame = vertical ? NSRect(x: 0, y: -offset, width: bounds.width, height: max(length, bounds.height)) : NSRect(x: -offset, y: 0, width: max(length, bounds.width), height: bounds.height)
    }
    override func scrollWheel(with e: NSEvent) {
        let d = vertical || abs(e.scrollingDeltaY) > abs(e.scrollingDeltaX) ? e.scrollingDeltaY : e.scrollingDeltaX
        scroll(to: offset - d * (e.hasPreciseScrollingDeltas ? 1 : 10))
    }
    /// Desplaza lo justo para que la pestaña se vea entera.
    func reveal(_ t: TerminalTab) {
        layoutSubtreeIfNeeded()
        guard let f = items.first(where: { $0.tab === t })?.frame else { return }
        let (a, b, room) = vertical ? (f.minY, f.maxY, bounds.height) : (f.minX, f.maxX, bounds.width)
        if a < offset { scroll(to: a) } else if b > offset + room { scroll(to: b - room) }
    }
    /// En coordenadas de la barra.
    func frame(of t: TerminalTab) -> NSRect {
        layoutSubtreeIfNeeded()
        return items.first { $0.tab === t }.map { convert($0.bounds, from: $0) } ?? .zero
    }
    @objc private func newTab() { AppDelegate.shared.perform("new_tab", from: owner?.current) }

    // MARK: Ratón

    fileprivate func drag(_ i: TabItem, to e: NSEvent) {
        guard let t = i.tab else { return }
        let p = list.convert(e.locationInWindow, from: nil)
        let before = items.filter { $0 !== i && (vertical ? $0.frame.midY < p.y : $0.frame.midX < p.x) }.count
        owner?.move(t, to: before)
    }
    fileprivate func menu(for t: TerminalTab) -> NSMenu {
        let m = NSMenu()
        m.addItem(BlockItem("Renombrar…") { [weak self] in self?.beginRename(t) })
        let colors = NSMenu(), c = NSMenuItem(title: "Color", action: nil, keyEquivalent: "")
        for k in TabColor.all {
            let i = BlockItem(k.label) { [weak self] in self?.owner?.setColor(t, k) }
            let rgb = theme.color(k)
            i.image = NSImage(size: NSSize(width: 12, height: 12), flipped: false) { NSColor(rgb: rgb).setFill(); NSBezierPath(ovalIn: $0.insetBy(dx: 1, dy: 1)).fill(); return true }
            i.state = t.color == k ? .on : .off; colors.addItem(i)
        }
        colors.addItem(.separator())
        let none = BlockItem("Ninguno") { [weak self] in self?.owner?.setColor(t, nil) }
        none.state = t.color == nil ? .on : .off; colors.addItem(none)
        c.submenu = colors; m.addItem(c)
        m.addItem(BlockItem(t.pinned ? "Soltar pestaña" : "Fijar pestaña") { [weak self] in self?.owner?.setPinned(t, !t.pinned) })
        m.addItem(.separator())
        m.addItem(BlockItem("Cerrar pestaña") { [weak self] in self?.owner?.requestClose(t) })
        return m
    }

    // MARK: Nombre

    func beginRename(_ t: TerminalTab) {
        endRename(save: true)
        guard let owner, owner.tabs.contains(where: { $0 === t }) else { return }
        renaming = t
        reload()
        (superview as? TabLayout)?.needsBar = true
        superview?.layoutSubtreeIfNeeded()
        reveal(t)
        let f = NSTextField(string: t.name ?? "")
        f.placeholderString = t.automaticTitle
        f.font = .systemFont(ofSize: 12); f.isBezeled = false; f.drawsBackground = true; f.focusRingType = .default
        f.cell?.isScrollable = true; f.cell?.wraps = false
        f.setAccessibilityLabel("Nombre de la pestaña")
        f.delegate = self
        field = f; list.addSubview(f); placeField()
        f.selectText(nil) // también le da el foco
    }
    private func placeField() {
        guard let f = field, let r = items.first(where: { $0.tab === renaming })?.frame else { return }
        f.frame = NSRect(x: r.minX + 8, y: r.midY - 9, width: max(20, r.width - 16), height: 18)
    }
    func endRename(save: Bool) {
        guard let t = renaming, let f = field else { return }
        // Antes de quitar el campo: al perder el foco vuelve a llamar aquí.
        renaming = nil; field = nil
        let text = f.stringValue, focused = f.currentEditor() != nil
        f.delegate = nil; f.removeFromSuperview()
        if save { owner?.rename(t, text) } else { reload() }
        (superview as? TabLayout)?.needsBar = isNeeded
        if focused, let c = owner?.current { c.focus(c.active) }
    }
    func control(_ c: NSControl, textView: NSTextView, doCommandBy s: Selector) -> Bool {
        switch s {
        case #selector(NSResponder.insertNewline(_:)): endRename(save: true); return true
        case #selector(NSResponder.cancelOperation(_:)): endRename(save: false); return true
        default: return false
        }
    }
    func controlTextDidEndEditing(_ n: Notification) { endRename(save: true) }
}

private final class FlippedView: NSView { override var isFlipped: Bool { true } }

/// Opción de menú con su acción.
private final class BlockItem: NSMenuItem {
    private let run: () -> Void
    init(_ title: String, _ run: @escaping () -> Void) {
        self.run = run
        super.init(title: title, action: #selector(go), keyEquivalent: "")
        target = self
    }
    required init(coder: NSCoder) { fatalError() }
    @objc private func go() { run() }
}

/// Una pestaña en la barra.
private final class TabItem: NSView {
    weak var tab: TerminalTab?
    private weak var bar: TabBar?
    private let label = NSTextField(labelWithString: ""), pin = NSImageView(), close = NSButton()
    private var selected = false, vertical = false, start: NSPoint?, dragging = false

    init(_ t: TerminalTab, _ b: TabBar) {
        tab = t; bar = b
        super.init(frame: .zero)
        label.font = .systemFont(ofSize: 12); label.lineBreakMode = .byTruncatingMiddle
        pin.image = NSImage(systemSymbolName: "pin.fill", accessibilityDescription: nil)?.withSymbolConfiguration(.init(pointSize: 10, weight: .regular))
        close.image = NSImage(systemSymbolName: "xmark", accessibilityDescription: nil)?.withSymbolConfiguration(.init(pointSize: 9, weight: .medium))
        close.isBordered = false; close.imagePosition = .imageOnly; close.target = self; close.action = #selector(closeTab)
        close.toolTip = "Cerrar pestaña"; pin.contentTintColor = .secondaryLabelColor; close.contentTintColor = .secondaryLabelColor
        [label, pin, close].forEach(addSubview)
        setAccessibilityElement(true); setAccessibilityRole(.radioButton)
    }
    required init?(coder: NSCoder) { fatalError() }
    override var isFlipped: Bool { true }
    override var mouseDownCanMoveWindow: Bool { false }

    func update(selected: Bool, vertical: Bool) {
        guard let t = tab else { return }
        self.selected = selected; self.vertical = vertical
        if label.stringValue != t.title { label.stringValue = t.title; toolTip = t.title }
        label.textColor = selected ? .labelColor : .secondaryLabelColor
        label.font = .systemFont(ofSize: 12, weight: selected ? .medium : .regular)
        label.isHidden = bar?.renaming === t
        pin.isHidden = !t.pinned || label.isHidden; close.isHidden = t.pinned || label.isHidden
        setAccessibilityLabel(t.title + (t.pinned ? ", fijada" : "") + (t.color.map { ", " + $0.label.lowercased() } ?? ""))
        setAccessibilityValue(selected ? 1 : 0)
        close.setAccessibilityLabel("Cerrar pestaña \(t.title)")
        needsLayout = true; needsDisplay = true
    }
    override func layout() {
        super.layout()
        let h = bounds.height, left: CGFloat = pin.isHidden ? 11 : 27
        pin.frame = NSRect(x: 9, y: (h - 14) / 2, width: 14, height: 14)
        close.frame = NSRect(x: bounds.width - 24, y: (h - 18) / 2, width: 18, height: 18)
        label.frame = NSRect(x: left, y: (h - 16) / 2, width: max(0, bounds.width - left - (close.isHidden ? 8 : 28)), height: 16)
    }
    override func draw(_ r: NSRect) {
        guard let bar, let t = tab else { return }
        if selected { bar.selectedColor.setFill(); bounds.fill() }
        if let c = t.color {
            NSColor(rgb: bar.theme.color(c)).setFill()
            (vertical ? NSRect(x: 0, y: 0, width: 3, height: bounds.height) : NSRect(x: 0, y: bounds.height - 3, width: bounds.width, height: 3)).fill()
        }
    }
    override func hitTest(_ p: NSPoint) -> NSView? {
        guard let v = super.hitTest(p) else { return nil }
        return v === close ? close : self
    }
    override func mouseDown(with e: NSEvent) {
        guard let t = tab, let bar else { return }
        start = e.locationInWindow; dragging = false
        if e.clickCount == 2 { bar.beginRename(t) } else { bar.endRename(save: true); bar.owner?.select(t) }
    }
    override func mouseDragged(with e: NSEvent) {
        guard let s = start, bar?.renaming == nil else { return }
        if !dragging, hypot(e.locationInWindow.x - s.x, e.locationInWindow.y - s.y) < 4 { return }
        dragging = true
        bar?.drag(self, to: e)
    }
    override func mouseUp(with e: NSEvent) { start = nil; dragging = false }
    override func menu(for e: NSEvent) -> NSMenu? { tab.flatMap { bar?.menu(for: $0) } }
    override func accessibilityPerformPress() -> Bool { if let t = tab { bar?.owner?.select(t) }; return true }
    @objc private func closeTab() { if let t = tab { bar?.owner?.requestClose(t) } }
}
