import AppKit
import QuartzCore
import TerminalCore

protocol TerminalViewDelegate: AnyObject {
    func terminal(_ v: TerminalView, perform action: String)
    func terminalChanged(_ v: TerminalView)
    func terminalFocused(_ v: TerminalView)
    func terminalExited(_ v: TerminalView)
}

/// Un panel: sesión + dibujo + entrada.
final class TerminalView: NSView, NSTextInputClient, NSSearchFieldDelegate {
    weak var delegate: TerminalViewDelegate?
    let session: Session
    private(set) var config: Config
    private var theme: Theme
    private var fontSize: Double
    private(set) var renderer: Renderer!
    private var metal: CAMetalLayer { layer as! CAMetalLayer }

    private(set) var cols: Int, rows: Int
    var oscTitle = ""
    private(set) var hasExited = false
    private let started = Date()

    private var framePending = false, lastFrame = 0.0
    private let dirtyLock = NSLock()
    private var dirtyQueued = false
    private var blinkTimer: Timer?, blinkOn = true
    private var lastBell = 0.0

    // Entrada
    private var marked = "", inKeyDown = false, typed = ""
    private var pressedButton: Int?, lastMouseCell = (-1, -1)
    private var selectionAnchor: (GridPoint, NSPoint)?, selectionUnit = 1
    private var autoscroll: Timer?, scrollRemainder: CGFloat = 0
    private var hoverLink: UInt16 = 0

    // Búsqueda
    private var searchBar: NSView?, searchField: NSSearchField?, searchLabel: NSTextField?
    private var matches: [SearchMatch] = [], matchIndex = 0

    static var pasteboard = NSPasteboard.general

    init(config: Config, directory: String?, fontSize: Double? = nil) throws {
        self.config = config
        self.fontSize = fontSize ?? config.fontSize
        theme = config.theme(dark: NSApp.isDark)
        cols = config.windowCols; rows = config.windowRows
        var o = Session.Options()
        o.cols = cols; o.rows = rows; o.scrollback = config.scrollbackLines
        o.directory = directory ?? config.workingDirectory
        if let c = config.command { o.command = ["/bin/sh", "-c", "exec " + c] }
        let theme = self.theme
        session = try Session(o) { t in
            t.baseColors = theme.colors
            t.defaultCursorShape = config.cursorStyle; t.defaultCursorBlink = config.cursorBlink
        }
        super.init(frame: .zero)
        wantsLayer = true
        layerContentsRedrawPolicy = .duringViewResize
        updateFont(scale: NSScreen.main?.backingScaleFactor ?? 2)
        registerForDraggedTypes([.fileURL, .string])
        session.onOutput = { [weak self] in self?.outputArrived() }
        session.onEvent = { [weak self] e in DispatchQueue.main.async { self?.handle(e) } }
        session.onExit = { [weak self] code in DispatchQueue.main.async { self?.exited(code) } }
        session.start()
    }
    required init?(coder: NSCoder) { fatalError() }

    /// Deja de usar la vista: cierra el proceso.
    func shutdown() {
        blinkTimer?.invalidate(); autoscroll?.invalidate()
        session.onOutput = nil; session.onEvent = nil; session.onExit = nil
        if !hasExited { session.terminate() }
    }

    override func makeBackingLayer() -> CALayer {
        let l = CAMetalLayer()
        l.device = Renderer.device; l.pixelFormat = .bgra8Unorm; l.framebufferOnly = true
        l.colorspace = CGColorSpace(name: CGColorSpace.sRGB)
        l.isOpaque = config.backgroundOpacity >= 1
        l.contentsGravity = .topLeft
        return l
    }
    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { true }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { false }
    override var mouseDownCanMoveWindow: Bool { false }

    // MARK: Geometría

    private var scale: CGFloat { window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 2 }
    private var padPx: (x: Int, y: Int) { (Int((config.paddingX * scale).rounded()), Int((config.paddingY * scale).rounded())) }

    private func updateFont(scale: CGFloat) {
        guard let device = Renderer.device else { return }
        let f = FontSet.get(family: config.fontFamily, size: fontSize, scale: scale, adjust: config.cellHeightAdjust, device: device)
        if renderer == nil { renderer = Renderer(font: f) } else { renderer.font = f }
    }
    func contentSize(cols: Int, rows: Int) -> NSSize {
        NSSize(width: CGFloat(cols * renderer.font.cellW) / scale + 2 * config.paddingX,
               height: CGFloat(rows * renderer.font.cellH) / scale + 2 * config.paddingY)
    }
    override func setFrameSize(_ s: NSSize) { super.setFrameSize(s); relayout() }
    override func viewDidChangeBackingProperties() { super.viewDidChangeBackingProperties(); updateFont(scale: scale); relayout() }
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        guard window != nil else { return }
        updateFont(scale: scale); relayout(); restartBlink()
    }

    private func relayout() {
        guard window != nil, bounds.width > 1, bounds.height > 1 else { return }
        let px = CGSize(width: (bounds.width * scale).rounded(), height: (bounds.height * scale).rounded())
        metal.contentsScale = scale; metal.drawableSize = px
        let f = renderer.font
        let c = max(2, (Int(px.width) - 2 * padPx.x) / f.cellW), r = max(1, (Int(px.height) - 2 * padPx.y) / f.cellH)
        if c != cols || r != rows {
            cols = c; rows = r
            matches = []
            session.resize(cols: c, rows: r, cellPixels: (f.cellW, f.cellH))
        } else { session.withTerminal { $0.cellPixelSize = (f.cellW, f.cellH) } }
        renderNow(synchronous: true)
    }

    func apply(_ c: Config) {
        let sizeChanged = c.fontSize != config.fontSize
        config = c
        if sizeChanged { fontSize = c.fontSize }
        theme = c.theme(dark: NSApp.isDark)
        let theme = self.theme
        session.withTerminal { t in
            t.baseColors = theme.colors
            t.defaultCursorShape = c.cursorStyle; t.defaultCursorBlink = c.cursorBlink
        }
        metal.isOpaque = c.backgroundOpacity >= 1
        updateFont(scale: scale); relayout(); restartBlink()
        delegate?.terminalChanged(self)
    }
    /// Cambio claro/oscuro del sistema.
    func appearanceChanged() {
        apply(config)
        if session.withTerminal({ $0.modes.colorSchemeReports }) {
            session.write(session.withTerminal { t in t.reportColorScheme(); return t.takeResponses() })
        }
    }
    var backgroundColor: UInt32 { session.withTerminal { $0.colors.background } }
    var currentFontSize: Double { fontSize }

    // MARK: Dibujo

    private func outputArrived() {
        dirtyLock.lock(); let queued = dirtyQueued; dirtyQueued = true; dirtyLock.unlock()
        if queued { return }
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            dirtyLock.lock(); dirtyQueued = false; dirtyLock.unlock()
            scheduleFrame()
        }
    }
    func scheduleFrame() {
        if framePending || window == nil || isHiddenOrHasHiddenAncestor { return }
        framePending = true
        let fps = Double(window?.screen?.maximumFramesPerSecond ?? 60)
        // Una ventana tapada se actualiza despacio: basta para miniaturas y ahorra energía.
        let interval = window!.occlusionState.contains(.visible) ? 1 / fps : 0.25
        let delay = max(0, lastFrame + interval - CACurrentMediaTime())
        DispatchQueue.main.asyncAfter(deadline: .now() + delay) { [weak self] in
            guard let self else { return }
            framePending = false; renderNow()
        }
    }
    private func renderNow(synchronous: Bool = false) {
        guard window != nil, renderer != nil else { return }
        lastFrame = CACurrentMediaTime()
        // Salida sincronizada (modo 2026): espera, como máximo un segundo.
        let hold = session.withTerminal { t -> Bool in
            if !synchronous, t.modes.syncOutput, let s = t.syncStarted, Date().timeIntervalSince(s) < 1 { return true }
            renderer.build(t, frameState)
            return false
        }
        if hold { DispatchQueue.main.asyncAfter(deadline: .now() + 0.02) { [weak self] in self?.scheduleFrame() }; return }
        metal.presentsWithTransaction = synchronous
        renderer.draw(to: metal, synchronous: synchronous)
        noteChange()
    }
    private var frameState: FrameState {
        var f = FrameState()
        f.focused = isFocused; f.cursorOn = blinkOn; f.preedit = marked; f.theme = theme
        f.boldIsBright = config.boldIsBright; f.opacity = config.backgroundOpacity
        f.dim = hasSiblings && window?.firstResponder !== self && searchBar == nil ? 1 - config.unfocusedSplitOpacity : 0
        (f.padX, f.padY) = padPx
        f.hoverLink = hoverLink
        if matchIndex < matches.count { f.searchMatch = matches[matchIndex] }
        return f
    }
    private var hasSiblings: Bool { (superview?.subviews.lazy.filter { $0 is TerminalView && !$0.isHidden }.count ?? 1) > 1 }
    func snapshot() -> CGImage? {
        session.withTerminal { renderer.build($0, frameState) }
        return renderer.snapshot(width: Int(metal.drawableSize.width), height: Int(metal.drawableSize.height))
    }

    private var changePending = false
    /// Avisa (con freno) de que el título o el directorio pueden haber cambiado.
    private func noteChange() {
        if changePending { return }
        changePending = true
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.4) { [weak self] in
            guard let self else { return }
            changePending = false; delegate?.terminalChanged(self)
        }
    }

    // MARK: Foco y parpadeo

    private var isFocused: Bool { window?.isKeyWindow == true && window?.firstResponder === self }
    override func becomeFirstResponder() -> Bool {
        DispatchQueue.main.async { [self] in focusChanged(); delegate?.terminalFocused(self) }
        return true
    }
    override func resignFirstResponder() -> Bool { DispatchQueue.main.async { [self] in focusChanged() }; return true }
    private var reportedFocus = false
    func focusChanged() {
        let f = isFocused
        restartBlink(); scheduleFrame()
        if f == reportedFocus { return }
        reportedFocus = f
        if session.withTerminal({ $0.modes.focusEvents }) { session.write(f ? "\u{1b}[I" : "\u{1b}[O") }
    }
    private func restartBlink() {
        blinkOn = true
        blinkTimer?.invalidate(); blinkTimer = nil
        guard isFocused else { return }
        let t = Timer(timeInterval: 0.6, repeats: true) { [weak self] _ in
            guard let self else { return }
            let blinks = session.withTerminal { $0.cursorBlink && $0.modes.cursorVisible }
            if !blinks { if !blinkOn { blinkOn = true; scheduleFrame() }; return }
            blinkOn.toggle(); scheduleFrame()
        }
        RunLoop.main.add(t, forMode: .common); blinkTimer = t
    }

    // MARK: Eventos del terminal

    private func handle(_ e: TerminalEvent) {
        switch e {
        case .title(let t): oscTitle = t; delegate?.terminalChanged(self)
        case .bell:
            let now = CACurrentMediaTime()
            if now - lastBell > 0.2 { lastBell = now; NSSound.beep(); if !NSApp.isActive { NSApp.requestUserAttention(.informationalRequest) } }
        case .clipboard(let s): copy(s)
        case .colorsChanged: delegate?.terminalChanged(self); scheduleFrame()
        case .workingDirectory: break // se consulta al sistema, sin depender del shell
        }
    }
    private func exited(_ code: Int32) {
        hasExited = true
        // Un fallo inmediato (p. ej. un comando inexistente) se deja a la vista.
        if code != 0 && Date().timeIntervalSince(started) < 1.5 {
            session.withTerminal { $0.feed("\r\n\u{1b}[0;33m[El proceso terminó con código \(code). Pulsa una tecla para cerrar.]\u{1b}[0m") }
            scheduleFrame()
        } else { delegate?.terminalExited(self) }
    }

    // MARK: Teclado

    override func performKeyEquivalent(with e: NSEvent) -> Bool {
        guard e.type == .keyDown, window?.firstResponder === self, let action = Shortcuts.action(for: e, in: config) else { return false }
        delegate?.terminal(self, perform: action)
        return true
    }

    private static let specialKeys: [UInt16: Key] = [
        36: .enter, 76: .enter, 48: .tab, 51: .backspace, 53: .escape, 126: .up, 125: .down, 123: .left, 124: .right,
        115: .home, 119: .end, 116: .pageUp, 121: .pageDown, 117: .delete, 114: .insert,
        122: .f(1), 120: .f(2), 99: .f(3), 118: .f(4), 96: .f(5), 97: .f(6), 98: .f(7), 100: .f(8), 101: .f(9), 109: .f(10),
        103: .f(11), 111: .f(12), 105: .f(13), 107: .f(14), 113: .f(15), 106: .f(16), 64: .f(17), 79: .f(18), 80: .f(19), 90: .f(20)]

    private func mods(_ f: NSEvent.ModifierFlags) -> KeyMods {
        var m: KeyMods = []
        if f.contains(.shift) { m.insert(.shift) }
        if f.contains(.option) { m.insert(.alt) }
        if f.contains(.control) { m.insert(.ctrl) }
        if f.contains(.command) { m.insert(.cmd) }
        return m
    }
    private func optionIsAlt(_ f: NSEvent.ModifierFlags) -> Bool {
        switch config.optionAsAlt {
        case "true": return true
        case "left": return f.rawValue & 0x20 != 0
        case "right": return f.rawValue & 0x40 != 0
        default: return false
        }
    }
    private func input(_ e: NSEvent, _ action: KeyAction, text: String, mods m: KeyMods) -> KeyInput? {
        if let k = Self.specialKeys[e.keyCode] { return KeyInput(k, m, action: action) }
        guard let base = e.characters(byApplyingModifiers: [])?.unicodeScalars.first else { return text.isEmpty ? nil : KeyInput(.char(0), m, text: text, action: action) }
        return KeyInput(.char(base.value), m, text: text, shifted: e.characters(byApplyingModifiers: .shift)?.unicodeScalars.first?.value, action: action)
    }

    override func keyDown(with e: NSEvent) {
        if hasExited { delegate?.terminalExited(self); return }
        if let action = Shortcuts.action(for: e, in: config) { delegate?.terminal(self, perform: action); return }
        NSCursor.setHiddenUntilMouseMoves(true)
        restartBlink()
        let f = e.modifierFlags
        var m = mods(f)
        let alt = f.contains(.option) && optionIsAlt(f)
        let hadMarked = !marked.isEmpty
        typed = ""
        if hadMarked || !(alt || f.contains(.control) || f.contains(.command)) {
            // Deja que macOS resuelva teclas muertas, acentos e IME.
            inKeyDown = true; interpretKeyEvents([e]); inKeyDown = false
            if !marked.isEmpty || (hadMarked && typed.isEmpty) { scheduleFrame(); return }
            if hadMarked { sendText(typed); return }
        } else if alt { typed = e.characters(byApplyingModifiers: f.intersection(.shift)) ?? "" }
        // ⌥ que compone un carácter (@, #, {…) no se envía además como Alt.
        if !alt, !typed.isEmpty { m.remove(.alt) }
        guard let k = input(e, e.isARepeat ? .repeated : .press, text: typed, mods: m) else { return }
        let out = session.withTerminal { t -> [UInt8] in
            let out = t.encode(k)
            if !out.isEmpty { t.scrollToBottom(); if t.selection != nil { t.selection = nil } }
            return out
        }
        session.write(out); scheduleFrame()
    }
    override func keyUp(with e: NSEvent) {
        guard !hasExited, session.withTerminal({ $0.kittyFlags & 2 != 0 }), let k = input(e, .release, text: "", mods: mods(e.modifierFlags)) else { return }
        session.send(k)
    }
    override func flagsChanged(with e: NSEvent) { updateHover(e) }
    override func doCommand(by selector: Selector) {} // evita el pitido: la tecla se codifica en keyDown

    func sendText(_ s: String) {
        guard !s.isEmpty, !hasExited else { return }
        session.withTerminal { $0.scrollToBottom() }
        session.write(s); scheduleFrame()
    }

    // MARK: NSTextInputClient

    private func plain(_ s: Any) -> String { (s as? NSAttributedString)?.string ?? s as? String ?? "" }
    func insertText(_ string: Any, replacementRange: NSRange) {
        marked = ""
        if inKeyDown { typed += plain(string) } else { sendText(plain(string)) } // emoji, dictado…
    }
    func setMarkedText(_ string: Any, selectedRange: NSRange, replacementRange: NSRange) { marked = plain(string); scheduleFrame() }
    func unmarkText() { marked = ""; scheduleFrame() }
    func selectedRange() -> NSRange { NSRange(location: 0, length: 0) }
    func markedRange() -> NSRange { marked.isEmpty ? NSRange(location: NSNotFound, length: 0) : NSRange(location: 0, length: marked.utf16.count) }
    func hasMarkedText() -> Bool { !marked.isEmpty }
    func attributedSubstring(forProposedRange range: NSRange, actualRange: NSRangePointer?) -> NSAttributedString? { nil }
    func validAttributesForMarkedText() -> [NSAttributedString.Key] { [] }
    func characterIndex(for point: NSPoint) -> Int { 0 }
    func firstRect(forCharacterRange range: NSRange, actualRange: NSRangePointer?) -> NSRect {
        let (x, y) = session.withTerminal { ($0.cursorX, $0.cursorY) }
        let r = NSRect(x: config.paddingX + CGFloat(x * renderer.font.cellW) / scale, y: config.paddingY + CGFloat(y * renderer.font.cellH) / scale,
                       width: CGFloat(renderer.font.cellW) / scale, height: CGFloat(renderer.font.cellH) / scale)
        return window?.convertToScreen(convert(r, to: nil)) ?? r
    }

    // MARK: Ratón

    private func cell(_ e: NSEvent) -> (x: Int, y: Int, px: Int, py: Int) {
        let p = convert(e.locationInWindow, from: nil)
        let px = Int(p.x * scale) - padPx.x, py = Int((p.y * scale).rounded(.down)) - padPx.y
        return (min(max(0, px / renderer.font.cellW), cols - 1), min(max(0, py / renderer.font.cellH), rows - 1), px, py)
    }
    private func point(_ e: NSEvent) -> GridPoint {
        let c = cell(e)
        return session.withTerminal { GridPoint(line: $0.viewTopAbs + c.y, col: c.x) }
    }
    /// Envía el evento al programa si pidió el ratón. ⇧ lo reserva para seleccionar.
    private func report(_ kind: Terminal.MouseKind, _ button: Int, _ e: NSEvent) -> Bool {
        guard !hasExited, kind == .release ? pressedButton != nil : !e.modifierFlags.contains(.shift) else { return false }
        let c = cell(e)
        let (on, bytes) = session.withTerminal { t -> (Bool, [UInt8]) in
            guard t.modes.mouse != .off, t.viewOffset == 0 else { return (false, []) }
            return (true, t.encodeMouse(kind, button: button, mods: mods(e.modifierFlags), x: c.x, y: c.y, px: c.px, py: c.py))
        }
        if !on { return false }
        if kind == .motion {
            if (c.x, c.y) == lastMouseCell { return true }
            lastMouseCell = (c.x, c.y)
        }
        session.write(bytes)
        return true
    }

    override func mouseDown(with e: NSEvent) {
        window?.makeFirstResponder(self)
        if e.modifierFlags.contains(.command), let s = session.withTerminal({ [p = point(e)] in $0.url(at: p) }), let u = URL(string: s) { open(u); return }
        if report(.press, 0, e) { pressedButton = 0; return }
        let p = point(e)
        selectionUnit = min(3, e.clickCount)
        session.withTerminal { t in
            if e.modifierFlags.contains(.shift), let s = t.selection {
                selectionAnchor = (s.anchor, e.locationInWindow); t.selection = Selection(anchor: s.anchor, head: p); return
            }
            selectionAnchor = (p, e.locationInWindow)
            t.selection = selectionUnit == 2 ? t.wordSelection(at: p) : selectionUnit == 3 ? t.lineSelection(at: p) : nil
        }
        scheduleFrame()
    }
    override func mouseDragged(with e: NSEvent) {
        if pressedButton != nil { _ = report(.motion, 0, e); return }
        extendSelection(e)
        let y = convert(e.locationInWindow, from: nil).y
        autoscroll?.invalidate(); autoscroll = nil
        if y < 0 || y > bounds.height {
            let t = Timer(timeInterval: 0.04, repeats: true) { [weak self] _ in
                guard let self else { return }
                session.withTerminal { $0.scrollView(by: y < 0 ? 1 : -1) }
                extendSelection(e)
            }
            RunLoop.main.add(t, forMode: .common); autoscroll = t
        }
    }
    private func extendSelection(_ e: NSEvent) {
        guard let (anchor, origin) = selectionAnchor else { return }
        let p = point(e)
        if selectionUnit == 1, p == anchor, abs(e.locationInWindow.x - origin.x) < CGFloat(renderer.font.cellW) / scale / 2 { return }
        session.withTerminal { t in
            if selectionUnit == 1 {
                t.selection = Selection(anchor: anchor, head: p, rectangular: e.modifierFlags.contains(.option))
            } else {
                let a = selectionUnit == 2 ? t.wordSelection(at: anchor) : t.lineSelection(at: anchor)
                let b = selectionUnit == 2 ? t.wordSelection(at: p) : t.lineSelection(at: p)
                t.selection = p < anchor ? Selection(anchor: a.end, head: b.start) : Selection(anchor: a.start, head: b.end)
            }
        }
        scheduleFrame()
    }
    override func mouseUp(with e: NSEvent) {
        autoscroll?.invalidate(); autoscroll = nil
        if pressedButton != nil { _ = report(.release, 0, e); pressedButton = nil; return }
        selectionAnchor = nil
        if config.copyOnSelect, let s = session.withTerminal({ $0.selectedText }) { copy(s) }
    }
    override func rightMouseDown(with e: NSEvent) {
        if report(.press, 2, e) { pressedButton = 2 } else { super.rightMouseDown(with: e) }
    }
    override func rightMouseUp(with e: NSEvent) { if pressedButton == 2 { _ = report(.release, 2, e); pressedButton = nil } else { super.rightMouseUp(with: e) } }
    override func rightMouseDragged(with e: NSEvent) { if pressedButton == 2 { _ = report(.motion, 2, e) } }
    override func otherMouseDown(with e: NSEvent) { if e.buttonNumber == 2, report(.press, 1, e) { pressedButton = 1 } }
    override func otherMouseUp(with e: NSEvent) { if pressedButton == 1 { _ = report(.release, 1, e); pressedButton = nil } }
    override func otherMouseDragged(with e: NSEvent) { if pressedButton == 1 { _ = report(.motion, 1, e) } }
    override func menu(for event: NSEvent) -> NSMenu? { window?.makeFirstResponder(self); return AppDelegate.contextMenu(config) }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach(removeTrackingArea)
        addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self))
    }
    override func mouseMoved(with e: NSEvent) { updateHover(e); if !e.modifierFlags.contains(.command) { _ = report(.motion, 3, e) } }
    override func mouseExited(with e: NSEvent) { setHover(0) }
    override func resetCursorRects() { addCursorRect(bounds, cursor: .iBeam) }
    private func updateHover(_ e: NSEvent) {
        guard e.modifierFlags.contains(.command), let w = window else { setHover(0); return }
        let local = convert(w.mouseLocationOutsideOfEventStream, from: nil)
        guard bounds.contains(local) else { return }
        let x = Int((local.x - config.paddingX) * scale) / renderer.font.cellW, y = Int((local.y - config.paddingY) * scale) / renderer.font.cellH
        let (id, isURL) = session.withTerminal { t -> (UInt16, Bool) in
            let p = GridPoint(line: t.viewTopAbs + y, col: x)
            guard let l = t.line(abs: p.line), x >= 0, x < l.cells.count else { return (0, false) }
            return (l.cells[x].link, t.url(at: p) != nil)
        }
        setHover(id); (isURL ? NSCursor.pointingHand : .iBeam).set()
    }
    private func setHover(_ id: UInt16) { if id != hoverLink { hoverLink = id; scheduleFrame() } }
    private func open(_ u: URL) {
        // Un enlace OSC 8 puede apuntar a cualquier esquema; solo se abren los habituales.
        if ["http", "https", "mailto"].contains(u.scheme?.lowercased() ?? "") { NSWorkspace.shared.open(u) }
        else if u.isFileURL { NSWorkspace.shared.activateFileViewerSelecting([u]) } else { NSSound.beep() }
    }

    override func scrollWheel(with e: NSEvent) {
        let lineH = CGFloat(renderer.font.cellH) / scale
        scrollRemainder += e.hasPreciseScrollingDeltas ? e.scrollingDeltaY / lineH : e.scrollingDeltaY * 3
        let n = Int(scrollRemainder)
        guard n != 0 else { return }
        scrollRemainder -= CGFloat(n)
        let c = cell(e)
        let bytes = session.withTerminal { t -> [UInt8] in
            if t.modes.mouse != .off, t.modes.mouse != .x10, !e.modifierFlags.contains(.shift), t.viewOffset == 0 {
                let one = t.encodeMouse(.press, button: n > 0 ? 64 : 65, mods: mods(e.modifierFlags), x: c.x, y: c.y, px: c.px, py: c.py)
                return Array(repeatElement(one, count: min(abs(n), 20)).joined())
            }
            if t.isAlt {
                guard t.modes.altScroll else { return [] }
                let one = t.encode(KeyInput(n > 0 ? .up : .down))
                return Array(repeatElement(one, count: min(abs(n), 50)).joined())
            }
            t.scrollView(by: n)
            return []
        }
        session.write(bytes); scheduleFrame()
    }

    // MARK: Portapapeles y arrastre

    private func copy(_ s: String) { Self.pasteboard.clearContents(); Self.pasteboard.setString(s, forType: .string) }
    func copySelection() { if let s = session.withTerminal({ $0.selectedText }) { copy(s) } }
    func pasteClipboard() {
        let pb = Self.pasteboard
        if let urls = pb.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL], !urls.isEmpty {
            paste(urls.map { Self.quote($0.path) }.joined(separator: " "))
        } else if let s = pb.string(forType: .string) { paste(s) }
    }
    static func quote(_ p: String) -> String {
        p.allSatisfy { $0.isLetter || $0.isNumber || "/._-+@%".contains($0) } ? p : "'" + p.replacingOccurrences(of: "'", with: "'\\''") + "'"
    }
    private func paste(_ s: String) {
        guard !s.isEmpty, !hasExited else { return }
        let go = { [self] in session.withTerminal { $0.scrollToBottom() }; session.paste(s); scheduleFrame() }
        let risky = config.pasteProtection && s.contains(where: \.isNewline) && !session.withTerminal { $0.modes.bracketedPaste }
        guard risky, let window else { go(); return }
        let a = NSAlert()
        a.messageText = "¿Pegar varias líneas?"
        a.informativeText = "El programa actual no admite pegado delimitado: cada línea podría ejecutarse al pegarla.\n\n" + s.prefix(300)
        a.addButton(withTitle: "Pegar"); a.addButton(withTitle: "Cancelar")
        a.beginSheetModal(for: window) { if $0 == .alertFirstButtonReturn { go() } }
    }
    override func draggingEntered(_ s: NSDraggingInfo) -> NSDragOperation { .copy }
    override func performDragOperation(_ s: NSDraggingInfo) -> Bool {
        let pb = s.draggingPasteboard
        if let urls = pb.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL], !urls.isEmpty {
            paste(urls.map { Self.quote($0.path) }.joined(separator: " ") + " ")
        } else if let t = pb.string(forType: .string) { paste(t) } else { return false }
        window?.makeFirstResponder(self)
        return true
    }

    // MARK: Acciones

    func perform(_ name: String, _ arg: String) -> Bool {
        switch name {
        case "copy_to_clipboard": copySelection()
        case "paste_from_clipboard": pasteClipboard()
        case "select_all": session.withTerminal { $0.selectAll() }
        case "increase_font_size": setFontSize(fontSize + (Double(arg) ?? 1))
        case "decrease_font_size": setFontSize(fontSize - (Double(arg) ?? 1))
        case "reset_font_size": setFontSize(config.fontSize)
        case "clear_screen": session.withTerminal { $0.clearAll() }
        case "reset": session.withTerminal { $0.fullReset() }
        case "scroll_to_top": session.withTerminal { $0.scrollView(by: .max / 2) }
        case "scroll_to_bottom": session.withTerminal { $0.scrollToBottom() }
        case "scroll_page_up": session.withTerminal { $0.scrollView(by: max(1, rows - 1)) }
        case "scroll_page_down": session.withTerminal { $0.scrollView(by: -max(1, rows - 1)) }
        case "text": sendText(Config.unescape(arg))
        case "start_search": startSearch()
        case "navigate_search": navigate(arg == "previous" ? 1 : -1)
        default: return false
        }
        scheduleFrame()
        return true
    }
    func setFontSize(_ s: Double) {
        fontSize = min(max(s, 4), 200)
        updateFont(scale: scale); relayout()
    }

    // MARK: Búsqueda

    private func startSearch() {
        if searchBar == nil {
            let bar = NSVisualEffectView(frame: NSRect(x: max(8, bounds.width - 328), y: 8, width: min(320, bounds.width - 16), height: 36))
            bar.material = .popover; bar.blendingMode = .withinWindow; bar.wantsLayer = true; bar.layer?.cornerRadius = 8
            bar.autoresizingMask = [.minXMargin, .maxYMargin]
            let field = NSSearchField(frame: NSRect(x: 8, y: 6, width: bar.bounds.width - 88, height: 24))
            field.placeholderString = "Buscar"; field.delegate = self; field.autoresizingMask = .width
            field.setAccessibilityLabel("Buscar en el terminal")
            let label = NSTextField(labelWithString: "")
            label.frame = NSRect(x: bar.bounds.width - 76, y: 10, width: 68, height: 16)
            label.font = .monospacedDigitSystemFont(ofSize: 11, weight: .regular); label.alignment = .right; label.textColor = .secondaryLabelColor
            bar.addSubview(field); bar.addSubview(label); addSubview(bar)
            searchBar = bar; searchField = field; searchLabel = label
        }
        window?.makeFirstResponder(searchField)
    }
    func endSearch() {
        guard searchBar != nil else { return }
        searchBar?.removeFromSuperview(); searchBar = nil; searchField = nil; searchLabel = nil
        matches = []; matchIndex = 0
        window?.makeFirstResponder(self); scheduleFrame()
    }
    func controlTextDidChange(_ n: Notification) { search() }
    private func search() {
        let q = searchField?.stringValue ?? ""
        matches = session.withTerminal { $0.search(q) }
        matchIndex = max(0, matches.count - 1) // empieza por lo más reciente
        showMatch()
    }
    /// -1: hacia lo más antiguo; +1: hacia lo más reciente.
    private func navigate(_ d: Int) {
        guard searchBar != nil else { return }
        let current = matchIndex < matches.count ? matches[matchIndex] : nil
        matches = session.withTerminal { $0.search(searchField?.stringValue ?? "") }
        guard !matches.isEmpty else { showMatch(); return }
        let i = current.flatMap { matches.firstIndex(of: $0) } ?? matches.count - 1
        matchIndex = (i + d + matches.count) % matches.count
        showMatch()
    }
    private func showMatch() {
        searchLabel?.stringValue = matches.isEmpty ? (searchField?.stringValue.isEmpty == false ? "0" : "") : "\(matches.count - matchIndex)/\(matches.count)"
        if matchIndex < matches.count { session.withTerminal { [m = matches[matchIndex]] in $0.reveal(abs: m.start.line) } }
        scheduleFrame()
    }
    func control(_ control: NSControl, textView: NSTextView, doCommandBy sel: Selector) -> Bool {
        switch sel {
        case #selector(NSResponder.insertNewline(_:)): navigate(NSEvent.modifierFlags.contains(.shift) ? 1 : -1)
        case #selector(NSResponder.cancelOperation(_:)): endSearch()
        default: return false
        }
        return true
    }

    // MARK: Accesibilidad

    override func isAccessibilityElement() -> Bool { true }
    override func accessibilityRole() -> NSAccessibility.Role? { .textArea }
    override func accessibilityLabel() -> String? { "Terminal" }
    override func accessibilityValue() -> Any? { session.withTerminal { $0.screenText } }
    override func accessibilitySelectedText() -> String? { session.withTerminal { $0.selectedText } }
}

extension NSApplication {
    var isDark: Bool { effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua }
}

enum Shortcuts {
    private static let keyNames: [UInt16: String] = [
        36: "enter", 76: "enter", 48: "tab", 53: "escape", 51: "backspace", 117: "delete", 123: "left", 124: "right", 125: "down", 126: "up",
        115: "home", 119: "end", 116: "pageup", 121: "pagedown", 114: "insert", 49: "space",
        122: "f1", 120: "f2", 99: "f3", 118: "f4", 96: "f5", 97: "f6", 98: "f7", 100: "f8", 101: "f9", 109: "f10", 103: "f11", 111: "f12"]

    static func action(for e: NSEvent, in c: Config) -> String? {
        let f = e.modifierFlags
        var m: Set<String> = []
        if f.contains(.command) { m.insert("cmd") }
        if f.contains(.option) { m.insert("alt") }
        if f.contains(.control) { m.insert("ctrl") }
        if f.contains(.shift) { m.insert("shift") }
        if let n = keyNames[e.keyCode] { return c.keybinds[KeyTrigger(mods: m, key: n)] }
        // Tecla base, o el carácter que produce ⇧ (p. ej. «=» en un teclado español).
        if let b = e.characters(byApplyingModifiers: [])?.lowercased(), let a = c.keybinds[KeyTrigger(mods: m, key: b)] { return a }
        if m.contains("shift"), m.count > 1, let s = e.characters(byApplyingModifiers: .shift)?.lowercased(), s.first?.isLetter == false {
            return c.keybinds[KeyTrigger(mods: m.subtracting(["shift"]), key: s)]
        }
        return nil
    }
    /// Equivalente de menú para mostrar el atajo.
    static func menuKey(_ t: KeyTrigger) -> (String, NSEvent.ModifierFlags) {
        var f: NSEvent.ModifierFlags = []
        if t.mods.contains("cmd") { f.insert(.command) }
        if t.mods.contains("alt") { f.insert(.option) }
        if t.mods.contains("ctrl") { f.insert(.control) }
        if t.mods.contains("shift") { f.insert(.shift) }
        let named: [String: Int] = ["up": NSUpArrowFunctionKey, "down": NSDownArrowFunctionKey, "left": NSLeftArrowFunctionKey, "right": NSRightArrowFunctionKey,
                                    "home": NSHomeFunctionKey, "end": NSEndFunctionKey, "pageup": NSPageUpFunctionKey, "pagedown": NSPageDownFunctionKey,
                                    "enter": 13, "tab": 9, "escape": 27, "backspace": 8, "delete": NSDeleteFunctionKey, "space": 32]
        if let v = named[t.key] { return (String(Unicode.Scalar(UInt32(v))!), f) }
        if t.key.hasPrefix("f"), let n = Int(t.key.dropFirst()) { return (String(Unicode.Scalar(UInt32(NSF1FunctionKey + n - 1))!), f) }
        return (t.key, f)
    }
}
