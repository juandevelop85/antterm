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
    private typealias CardButton = (card: UInt32, action: CardAction, enabled: Bool)

    weak var delegate: TerminalViewDelegate?
    let session: Session
    private(set) var config: Config
    private(set) var theme: Theme
    private var fontSize: Double
    private(set) var renderer: Renderer!
    private var metal: CAMetalLayer { layer as! CAMetalLayer }

    private(set) var cols: Int, rows: Int
    var oscTitle = ""
    private(set) var hasExited = false, failedToStart = false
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
    private var autoscroll: Timer?, scrollLines: CGFloat = 0, scrollPixels: CGFloat = 0, scrollEnd: Timer?
    private var hoverLink: UInt16 = 0

    // Tarjetas
    private(set) var selectedCard: UInt32?
    /// Posición del ratón en la vista; nil fuera de ella o mientras se escribe.
    private var pointer: NSPoint?
    private var hoverCard: UInt32?, hoverButton: CardAction?
    private var pressedCardButton: CardButton?
    /// El último cursor puesto por un botón: la mano.
    private(set) var hasHandCursor = false
    /// Solo mientras hay un comando en marcha: su tiempo cambia aunque no escriba nada.
    private var cardTick: Timer?
    /// La tecla que se quedó la vista: el programa tampoco debe saber que se soltó.
    private var keptKey: UInt16?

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
        o.cards = config.commandCards
        if let c = config.command { o.command = ["/bin/sh", "-c", "exec " + c] }
        let theme = self.theme
        session = try Session(o) { t in
            t.baseColors = theme.colors
            t.defaultCursorShape = config.cursorStyle; t.defaultCursorBlink = config.cursorBlink
            t.setCardsVisible(config.commandCards)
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
        blinkTimer?.invalidate(); autoscroll?.invalidate(); scrollEnd?.invalidate(); cardTick?.invalidate()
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
        let pt = { (v: CGFloat) in Int((v * scale).rounded()) }
        session.withTerminal { $0.setMetrics(cell: f.cellH, header: f.cellH + pt(CardLook.header), gap: pt(CardLook.gap)) }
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
            t.setCardsVisible(c.commandCards)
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
            // En una pestaña oculta no se dibuja, pero su título sigue al día.
            if isHiddenOrHasHiddenAncestor { noteChange() } else { scheduleFrame() }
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
        var tick: TimeInterval?
        let hold = session.withTerminal { t -> Bool in
            if !synchronous, t.modes.syncOutput, let s = t.syncStarted, Date().timeIntervalSince(s) < 1 { return true }
            updateCards(t)
            renderer.build(t, frameState)
            tick = t.nextTick
            return false
        }
        if hold { DispatchQueue.main.asyncAfter(deadline: .now() + 0.02) { [weak self] in self?.scheduleFrame() }; return }
        updateCursor()
        metal.presentsWithTransaction = synchronous
        renderer.draw(to: metal, synchronous: synchronous)
        cardTick?.invalidate(); cardTick = nil
        if let tick {
            let t = Timer(timeInterval: tick + 0.005, repeats: false) { [weak self] _ in self?.scheduleFrame() }
            RunLoop.main.add(t, forMode: .common); cardTick = t
        }
        noteChange()
    }
    private var frameState: FrameState {
        var f = FrameState()
        f.focused = isFocused; f.cursorOn = blinkOn; f.preedit = marked; f.theme = theme
        f.boldIsBright = config.boldIsBright; f.opacity = config.backgroundOpacity
        f.dim = hasSiblings && window?.firstResponder !== self && searchBar == nil ? 1 - config.unfocusedSplitOpacity : 0
        (f.padX, f.padY) = padPx; f.scale = scale
        f.selectedCard = selectedCard; f.hoverCard = hoverCard; f.hoverButton = hoverButton
        f.hoverLink = hoverLink
        if matchIndex < matches.count { f.searchMatch = matches[matchIndex] }
        return f
    }
    private var hasSiblings: Bool { (superview?.subviews.lazy.filter { $0 is TerminalView && !$0.isHidden }.count ?? 1) > 1 }
    func snapshot() -> CGImage? {
        session.withTerminal { updateCards($0); renderer.build($0, frameState) }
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

    var isTicking: Bool { cardTick != nil }
    override func viewDidUnhide() { super.viewDidUnhide(); scheduleFrame() } // oculta no se dibuja, ni sigue el tiempo

    // MARK: Tarjetas

    /// Pone al día la tarjeta seleccionada y la que está bajo el ratón: pueden irse, o moverse sin que se mueva él.
    private func updateCards(_ t: Terminal) {
        if let id = selectedCard, t.stepCard(from: id, by: 0) == nil { selectedCard = nil }
        hoverCard = pointer.flatMap { card(at: $0, t) }
        hoverButton = pointer.flatMap { button(at: $0, t) }.flatMap { $0.enabled ? $0.action : nil }
    }
    /// Tarjeta con cabecera en un punto de la vista, contando su marco.
    private func card(at p: NSPoint, _ t: Terminal) -> UInt32? {
        let y = place(p).y, reach = Int(CardLook.reach * scale)
        return t.layout().frames.first { $0.state != .writing && ($0.top - reach..<$0.bottom + reach).contains(y) }?.card
    }
    /// Al desplazarse o llegar texto, un botón puede irse de debajo del ratón sin que este se mueva.
    private func updateCursor() {
        guard hasHandCursor != (hoverButton != nil) else { return }
        hasHandCursor.toggle()
        (hasHandCursor ? NSCursor.pointingHand : .iBeam).set()
    }
    /// Botón que se ve en un punto, aunque no se pueda usar: solo los tienen la tarjeta seleccionada y la que está bajo el ratón.
    private func button(at p: NSPoint, _ t: Terminal) -> CardButton? {
        let at = place(p)
        guard (0..<cols * renderer.font.cellW).contains(at.x), (0..<rows * renderer.font.cellH).contains(at.y), case .header(let id, let col) = t.hit(col: at.col, y: at.y),
              let b = t.cardHeader(id, buttons: true)?.buttons.first(where: { ($0.from..<$0.to).contains(col) }) else { return nil }
        return (id, b.action, b.enabled)
    }
    private func selectCard(by delta: Int) {
        session.withTerminal { t in
            let next = t.stepCard(from: selectedCard, by: delta)
            if let next { t.selection = nil; t.revealCard(next) } else if selectedCard != nil { t.scrollToBottom() }
            selectedCard = next
        }
    }
    private func perform(_ action: CardAction, on id: UInt32) {
        guard action == .repeat else {
            if let s = session.withTerminal({ $0.cardText(id, action) }) { copy(s) } else { NSSound.beep() }
            return
        }
        // Comprobar y preparar el texto con el mismo cerrojo: si el programa cambia de modo entre medias, un salto de línea ejecutaría.
        let bytes = session.withTerminal { t -> [UInt8]? in
            guard !hasExited, t.canRepeat(id), let s = t.cardText(id, .repeat) else { return nil }
            t.scrollToBottom(); t.selection = nil
            return t.encodePaste(s)
        }
        guard let bytes else { NSSound.beep(); return }
        selectedCard = nil
        session.write(bytes); scheduleFrame()
    }
    @objc private func cardMenuAction(_ i: NSMenuItem) {
        if let id = i.representedObject as? UInt32, let a = CardAction(rawValue: UInt8(i.tag)) { perform(a, on: id) }
    }
    private func cardItems(at p: NSPoint) -> [NSMenuItem] {
        session.withTerminal { t in
            guard let id = card(at: p, t) else { return [] }
            let cut = t.layout().frames.first { $0.card == id }?.incomplete == true
            func reason(_ a: CardAction) -> String {
                if a == .copyOutput || a == .copyAll { return cut ? "Falta parte de la salida" : "No hay salida" }
                guard let s = t.cardText(id, .copyCommand) else { return "No se conoce el comando exacto" }
                return a == .repeat && s.contains(where: \.isNewline) && !t.modes.bracketedPaste ? "Este shell ejecutaría cada línea al escribirla" : "Hace falta un prompt vacío"
            }
            return [("Copiar comando", CardAction.copyCommand), ("Copiar salida", .copyOutput), ("Copiar todo", .copyAll), ("Repetir", .repeat)].map { title, action in
                let ok = action == .repeat ? t.canRepeat(id) : t.cardText(id, action) != nil
                // Sin acción, el menú lo desactiva.
                let i = NSMenuItem(title: title, action: ok ? #selector(cardMenuAction(_:)) : nil, keyEquivalent: "")
                i.target = self; i.tag = Int(action.rawValue); i.representedObject = id
                if !ok { i.toolTip = reason(action) }
                return i
            }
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
            failedToStart = true
            session.withTerminal { $0.feed("\r\n\u{1b}[0;33m[El proceso terminó con código \(code). Pulsa una tecla para cerrar.]\u{1b}[0m") }
            scheduleFrame()
        } else { delegate?.terminalExited(self) }
    }

    // MARK: Teclado

    /// Los atajos de las tarjetas solo lo son donde las hay: en la vista clásica o con vim, la tecla es del programa.
    private func shortcut(_ e: NSEvent) -> String? {
        Shortcuts.action(for: e, in: config).flatMap { ["previous_command", "next_command"].contains($0) && !session.withTerminal { $0.cardsActive } ? nil : $0 }
    }
    override func performKeyEquivalent(with e: NSEvent) -> Bool {
        guard e.type == .keyDown, window?.firstResponder === self, let action = shortcut(e) else { return false }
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
        if e.isARepeat, keptKey == e.keyCode { return }
        keptKey = nil
        if let action = shortcut(e) { delegate?.terminal(self, perform: action); return }
        NSCursor.setHiddenUntilMouseMoves(true)
        pointer = nil
        restartBlink()
        let f = e.modifierFlags
        if e.keyCode == 53, marked.isEmpty, f.isDisjoint(with: [.command, .control, .option, .shift]), let id = selectedCard {
            selectedCard = nil; scheduleFrame()
            if session.withTerminal({ $0.stepCard(from: id, by: 0) }) != nil { keptKey = e.keyCode; return }
        }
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
        if !out.isEmpty { selectedCard = nil }
        session.write(out); scheduleFrame()
    }
    override func keyUp(with e: NSEvent) {
        if keptKey == e.keyCode { keptKey = nil; return }
        guard !hasExited, session.withTerminal({ $0.kittyFlags & 2 != 0 }), let k = input(e, .release, text: "", mods: mods(e.modifierFlags)) else { return }
        session.send(k)
    }
    override func flagsChanged(with e: NSEvent) { updateHover(e) }
    override func doCommand(by selector: Selector) {} // evita el pitido: la tecla se codifica en keyDown

    func sendText(_ s: String) {
        guard !s.isEmpty, !hasExited else { return }
        session.withTerminal { $0.scrollToBottom() }
        selectedCard = nil
        session.write(s); scheduleFrame()
    }

    // MARK: NSTextInputClient

    private func plain(_ s: Any) -> String { (s as? NSAttributedString)?.string ?? s as? String ?? "" }
    func insertText(_ string: Any, replacementRange: NSRange) {
        marked = ""
        if inKeyDown { typed += plain(string) } else { sendText(plain(string)) } // emoji, dictado…
    }
    func setMarkedText(_ string: Any, selectedRange: NSRange, replacementRange: NSRange) {
        marked = plain(string)
        // Solo se ve al final, donde se escribe.
        if !marked.isEmpty { selectedCard = nil; session.withTerminal { $0.scrollToBottom() } }
        scheduleFrame()
    }
    func unmarkText() { marked = ""; scheduleFrame() }
    func selectedRange() -> NSRange { NSRange(location: 0, length: 0) }
    func markedRange() -> NSRange { marked.isEmpty ? NSRange(location: NSNotFound, length: 0) : NSRange(location: 0, length: marked.utf16.count) }
    func hasMarkedText() -> Bool { !marked.isEmpty }
    func attributedSubstring(forProposedRange range: NSRange, actualRange: NSRangePointer?) -> NSAttributedString? { nil }
    func validAttributesForMarkedText() -> [NSAttributedString.Key] { [] }
    func characterIndex(for point: NSPoint) -> Int { 0 }
    func firstRect(forCharacterRange range: NSRange, actualRange: NSRangePointer?) -> NSRect {
        // Si se está leyendo el historial, donde quedará al volver abajo.
        let (x, y) = session.withTerminal { $0.layout().cursor ?? $0.cursorAtEnd }
        let r = NSRect(x: config.paddingX + CGFloat(x * renderer.font.cellW) / scale, y: config.paddingY + CGFloat(y) / scale,
                       width: CGFloat(renderer.font.cellW) / scale, height: CGFloat(renderer.font.cellH) / scale)
        return window?.convertToScreen(convert(r, to: nil)) ?? r
    }

    // MARK: Ratón

    /// Columna dibujada y píxeles desde la esquina de la rejilla; puede quedar fuera de ella.
    private func place(_ p: NSPoint) -> (col: Int, x: Int, y: Int) {
        let x = Int(p.x * scale) - padPx.x
        return (x / renderer.font.cellW, x, Int((p.y * scale).rounded(.down)) - padPx.y)
    }
    private func place(_ e: NSEvent) -> (col: Int, x: Int, y: Int) { place(convert(e.locationInWindow, from: nil)) }
    private func hit(_ e: NSEvent) -> Hit { let p = place(e); return session.withTerminal { $0.hit(col: p.col, y: p.y) } }
    /// Celda más cercana, para seleccionar.
    private func point(_ e: NSEvent) -> GridPoint {
        switch hit(e) {
        case .cell(let p), .gap(let p):
            // Un rectángulo sigue al ratón aunque la fila acabe antes, como la del comando.
            guard e.modifierFlags.contains(.option) else { return p }
            let col = place(e).col
            return session.withTerminal { t in
                let from = t.layout().rows.first { $0.line == p.line }?.from ?? 0
                return GridPoint(line: p.line, col: min(max(0, col) + from, t.cols - 1))
            }
        case .header(let card, let col):
            // La primera fila bajo la cabecera o, si no se ve, la última de encima.
            return session.withTerminal { t in
                let l = t.layout(), y = l.frames.first { $0.card == card }?.header ?? 0
                guard let r = l.rows.first(where: { $0.y > y }) ?? l.rows.last else { return GridPoint(line: t.viewTopAbs, col: 0) }
                return GridPoint(line: r.line, col: min(r.from + col, t.cols - 1))
            }
        }
    }
    /// Celda y píxel de la pantalla del programa bajo el ratón. Las filas pueden estar dibujadas en otra altura.
    private func screenPlace(_ e: NSEvent, _ t: Terminal) -> (x: Int, y: Int, px: Int, py: Int) {
        let p = place(e), c = t.screenCell(col: p.col, y: p.y), f = renderer.font, line = t.firstAbsLine + t.scrollbackCount + c.y
        let r = t.layout().rows.first { $0.line == line }
        return (c.x, c.y, p.x + (r?.from ?? 0) * f.cellW, p.y + c.y * f.cellH - (r?.y ?? c.y * f.cellH))
    }
    /// Envía el evento al programa si pidió el ratón. ⇧ lo reserva para seleccionar.
    private func report(_ kind: Terminal.MouseKind, _ button: Int, _ e: NSEvent) -> Bool {
        guard !hasExited, kind == .release ? pressedButton != nil : !e.modifierFlags.contains(.shift) else { return false }
        let report = session.withTerminal { t -> (x: Int, y: Int, bytes: [UInt8])? in
            guard t.modes.mouse != .off, t.atBottom else { return nil }
            let c = screenPlace(e, t)
            return (c.x, c.y, t.encodeMouse(kind, button: button, mods: mods(e.modifierFlags), x: c.x, y: c.y, px: c.px, py: c.py))
        }
        guard let report else { return false }
        if kind == .motion {
            if (report.x, report.y) == lastMouseCell { return true }
            lastMouseCell = (report.x, report.y)
        }
        session.write(report.bytes)
        return true
    }

    override func mouseDown(with e: NSEvent) {
        window?.makeFirstResponder(self)
        if e.modifierFlags.contains(.command), case .cell(let p) = hit(e), let s = session.withTerminal({ $0.url(at: p) }), let u = URL(string: s) { open(u); return }
        let at = convert(e.locationInWindow, from: nil)
        if let b = session.withTerminal({ button(at: at, $0) }), b.card == hoverCard || b.card == selectedCard { pressedCardButton = b; return }
        if report(.press, 0, e) { pressedButton = 0; return }
        selectedCard = nil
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
        if pressedCardButton != nil { return }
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
        let selecting = selectionAnchor != nil
        selectionAnchor = nil
        if let b = pressedCardButton {
            pressedCardButton = nil
            let at = convert(e.locationInWindow, from: nil)
            if let now = session.withTerminal({ button(at: at, $0) }), now == b, b.enabled, e.clickCount < 2 { perform(b.action, on: b.card) } // un doble clic no repite dos veces
            followSoon(after: NSEvent.doubleClickInterval) // hasta entonces, el botón tampoco se mueve
            return
        }
        if pressedButton != nil { _ = report(.release, 0, e); pressedButton = nil; return }
        if selecting { session.withTerminal { if $0.selection != nil { $0.keepView() } } }
        followSoon(after: NSEvent.doubleClickInterval) // puede venir otro clic en el mismo sitio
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
    override func menu(for event: NSEvent) -> NSMenu? { window?.makeFirstResponder(self); return AppDelegate.contextMenu(config, card: cardItems(at: convert(event.locationInWindow, from: nil))) }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach(removeTrackingArea)
        addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self))
    }
    override func mouseMoved(with e: NSEvent) { movePointer(convert(e.locationInWindow, from: nil)); updateHover(e); if !e.modifierFlags.contains(.command) { _ = report(.motion, 3, e) } }
    override func mouseExited(with e: NSEvent) { setHover(0); movePointer(nil) }
    private func movePointer(_ p: NSPoint?) {
        let old = (hoverCard, hoverButton)
        pointer = p
        session.withTerminal { updateCards($0) }
        updateCursor()
        if old != (hoverCard, hoverButton) { scheduleFrame() }
    }
    override func resetCursorRects() { addCursorRect(bounds, cursor: .iBeam) }
    private func updateHover(_ e: NSEvent) {
        guard e.modifierFlags.contains(.command), let w = window else { setHover(0); return }
        let local = convert(w.mouseLocationOutsideOfEventStream, from: nil)
        guard bounds.contains(local) else { return }
        let at = place(local)
        let (id, isURL) = session.withTerminal { t -> (UInt16, Bool) in
            guard (0..<cols).contains(at.col), at.y < rows * renderer.font.cellH, case .cell(let p) = t.hit(col: at.col, y: at.y),
                  let l = t.line(abs: p.line), p.col < l.cells.count else { return (0, false) }
            return (l.cells[p.col].link, t.url(at: p) != nil)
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
        let precise = e.hasPreciseScrollingDeltas
        scrollEnd?.invalidate(); scrollEnd = nil
        defer { if precise { followAfterTouch(e) } }
        let bytes = session.withTerminal { t -> [UInt8]? in // nil: aún no llega a moverse
            let reports = t.modes.mouse != .off && t.modes.mouse != .x10 && !e.modifierFlags.contains(.shift) && t.atBottom
            if precise, !reports, !t.isAlt {
                let n = Self.whole(&scrollPixels, e.scrollingDeltaY * scale)
                guard n != 0 else { return nil }
                t.scroll(px: n)
                return []
            }
            let n = Self.whole(&scrollLines, precise ? e.scrollingDeltaY * scale / CGFloat(renderer.font.cellH) : e.scrollingDeltaY * 3)
            guard n != 0 else { return nil }
            if reports {
                let c = screenPlace(e, t)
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
        guard let bytes else { return }
        session.write(bytes); scheduleFrame()
    }
    /// Un roce del trackpad no puede dejar la vista a unos píxeles del final, sin cursor y sin seguir la salida.
    private func followAfterTouch(_ e: NSEvent) {
        let done = !e.phase.isDisjoint(with: [.ended, .cancelled]), momentumDone = !e.momentumPhase.isDisjoint(with: [.ended, .cancelled])
        // Algunos ratones mandan píxeles sin fases: no avisan de que terminan.
        guard done || momentumDone || (e.phase.isEmpty && e.momentumPhase.isEmpty) else { return }
        if momentumDone { followIfClose(); return }
        // Tras el gesto puede venir la inercia, o el siguiente paso de un ratón sin fases: volver ya daría un salto.
        followSoon()
    }
    private func followSoon(after wait: TimeInterval = 0.2) {
        scrollEnd?.invalidate()
        let t = Timer(timeInterval: wait, repeats: false) { [weak self] _ in self?.followIfClose() }
        RunLoop.main.add(t, forMode: .common); scrollEnd = t
    }
    private func followIfClose() {
        // Con el botón pulsado, la vista no se mueve bajo el puntero: se vuelve a mirar al soltarlo.
        if selectionAnchor != nil || pressedCardButton != nil { return }
        let follow = session.withTerminal { t in
            guard !t.atBottom, t.shouldFollow else { return false }
            t.scrollToBottom()
            return true
        }
        if follow { scrollPixels = 0; scheduleFrame() }
    }
    /// Suma un movimiento y devuelve su parte entera; el resto queda para el siguiente.
    private static func whole(_ rest: inout CGFloat, _ delta: CGFloat) -> Int {
        rest += delta
        let n = Int(rest)
        rest -= CGFloat(n)
        return n
    }

    // MARK: Portapapeles y arrastre

    private func copy(_ s: String) { Self.pasteboard.clearContents(); Self.pasteboard.setString(s, forType: .string) }
    /// El texto seleccionado o, si no hay, la salida de la tarjeta seleccionada.
    func copySelection() {
        if let s = session.withTerminal({ $0.selectedText }) { copy(s) } else if let id = selectedCard { perform(.copyOutput, on: id) }
    }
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
        let go = { [self] in selectedCard = nil; session.withTerminal { $0.scrollToBottom() }; session.paste(s); scheduleFrame() }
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
        case "previous_command": selectCard(by: -1)
        case "next_command": selectCard(by: 1)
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
    override func accessibilityValue() -> Any? { session.withTerminal { $0.accessibleText } }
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
