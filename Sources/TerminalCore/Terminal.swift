import Foundation

public enum TerminalEvent: Equatable {
    case title(String)
    case bell
    case clipboard(String)
    case workingDirectory(String)
    case colorsChanged
}

public enum CursorShape: String { case block, underline, bar }
public enum MouseMode: Int { case off = 0, x10 = 9, normal = 1000, button = 1002, any = 1003 }
public enum MouseFormat { case legacy, utf8, sgr, urxvt, sgrPixels }

public struct Modes {
    public var appCursor = false, appKeypad = false, reverseVideo = false, origin = false
    public var autowrap = true, cursorVisible = true, reverseWrap = false, lrMargins = false
    public var insert = false, newline = false
    public var bracketedPaste = false, focusEvents = false, altScroll = true
    public var syncOutput = false, inBandResize = false, colorSchemeReports = false
    public var mouse = MouseMode.off
    public var mouseFormat = MouseFormat.legacy
}

public struct ColorScheme: Equatable {
    public var foreground: UInt32 = 0xFFFFFF
    public var background: UInt32 = 0x000000
    public var cursor: UInt32? = nil
    public var palette: [UInt32] = ColorScheme.xtermPalette
    public init() {}

    public static let xtermPalette: [UInt32] = {
        var p: [UInt32] = [0x000000, 0xCD0000, 0x00CD00, 0xCDCD00, 0x0000EE, 0xCD00CD, 0x00CDCD, 0xE5E5E5,
                           0x7F7F7F, 0xFF0000, 0x00FF00, 0xFFFF00, 0x5C5CFF, 0xFF00FF, 0x00FFFF, 0xFFFFFF]
        let s: [UInt32] = [0, 95, 135, 175, 215, 255]
        for r in s { for g in s { for b in s { p.append(r << 16 | g << 8 | b) } } }
        for i in 0..<24 { let v = UInt32(8 + i * 10); p.append(v << 16 | v << 8 | v) }
        return p
    }()
}

/// Emulador VT. No es seguro entre hilos: `Session` lo protege con un cerrojo.
public final class Terminal {
    struct Cursor { var x = 0, y = 0, pendingWrap = false }
    struct SavedCursor {
        var cursor = Cursor(), pen = Cell(), origin = false
        var g0 = false, g1 = false, shiftOut = false
    }

    public private(set) var cols: Int
    public private(set) var rows: Int
    public internal(set) var modes = Modes()
    public internal(set) var title = ""

    // Pantalla activa e inactiva (se intercambian al entrar en la alternativa).
    var lines: [Line]
    var otherLines: [Line]
    var history: Scrollback
    public internal(set) var isAlt = false

    var cur = Cursor()
    var pen = Cell()
    var saved = SavedCursor(), otherSaved = SavedCursor()
    var top = 0, bottom: Int, left = 0, right: Int
    var tabs: [Bool]
    var g0Special = false, g1Special = false, shiftOut = false
    var lastPrinted: UInt32 = 0

    public internal(set) var cursorShape = CursorShape.block
    public internal(set) var cursorBlink = true
    public var defaultCursorShape = CursorShape.block { didSet { cursorShape = defaultCursorShape } }
    public var defaultCursorBlink = true { didSet { cursorBlink = defaultCursorBlink } }

    /// Colores configurados y colores efectivos (los programas pueden cambiarlos con OSC).
    public var baseColors = ColorScheme() { didSet { colors = baseColors } }
    public internal(set) var colors = ColorScheme()

    // Protocolo de teclado Kitty: pila por pantalla.
    var kittyStack: [Int] = [0], otherKittyStack: [Int] = [0]
    public var kittyFlags: Int { kittyStack.last ?? 0 }

    var links: [String] = [""]
    var linkIndex: [String: UInt16] = [:]
    var titleStack: [String] = []

    /// Líneas que la vista está desplazada hacia arriba en el historial.
    public private(set) var viewOffset = 0
    public var selection: Selection?
    public private(set) var syncStarted: Date?

    public private(set) var events: [TerminalEvent] = []
    public private(set) var responses: [UInt8] = []
    /// Tamaño de celda en píxeles para informes; lo fija la vista.
    public var cellPixelSize: (w: Int, h: Int) = (8, 16)

    // Estado del analizador (Parser.swift).
    var state = ParserState.ground
    var params = UnsafeMutablePointer<Int>.allocate(capacity: 32)
    var paramCount = 0
    var paramIsSub: UInt32 = 0
    var prefix: UInt8 = 0, intermediate: UInt8 = 0
    var stringBuffer: [UInt8] = []
    var stringOverflow = false
    var utf8Need = 0, utf8Acc: UInt32 = 0, utf8Low: UInt8 = 0x80, utf8High: UInt8 = 0xBF
    let widths = CharWidth.table

    public init(cols: Int = 80, rows: Int = 24, scrollback: Int = 10_000) {
        let c = max(1, cols), r = max(1, rows)
        self.cols = c; self.rows = r
        lines = (0..<r).map { _ in Line(cols: c) }
        otherLines = lines
        history = Scrollback(limit: scrollback)
        bottom = r - 1; right = c - 1
        tabs = Terminal.defaultTabs(c)
    }
    deinit { params.deallocate() }

    static func defaultTabs(_ n: Int) -> [Bool] { (0..<n).map { $0 % 8 == 0 } }

    func emit(_ e: TerminalEvent) { if events.count < 256 { events.append(e) } }
    func respond(_ s: String) { if responses.count < 1 << 20 { responses.append(contentsOf: s.utf8) } }
    public func takeEvents() -> [TerminalEvent] { defer { events.removeAll() }; return events }
    public func takeResponses() -> [UInt8] { defer { responses.removeAll() }; return responses }

    // MARK: Lectura para dibujar

    public var cursorX: Int { cur.x }
    public var cursorY: Int { cur.y }
    public var scrollbackCount: Int { isAlt ? 0 : history.count }
    /// Número absoluto de la primera línea conservada.
    public var firstAbsLine: Int { isAlt ? altAbsBase : history.dropped }
    private var altAbsBase: Int { history.dropped + history.count }
    public var totalLines: Int { scrollbackCount + rows }
    /// Línea absoluta de la primera fila visible.
    public var viewTopAbs: Int { firstAbsLine + scrollbackCount - viewOffset }

    public func line(abs n: Int) -> Line? {
        let i = n - firstAbsLine
        guard i >= 0, i < totalLines else { return nil }
        return i < scrollbackCount ? history[i] : lines[i - scrollbackCount]
    }
    public func scrollView(by delta: Int) { viewOffset = min(max(0, viewOffset + delta), scrollbackCount) }
    public func scrollToBottom() { viewOffset = 0 }
    public func reveal(abs n: Int) {
        if n >= viewTopAbs && n < viewTopAbs + rows { return }
        viewOffset = min(max(0, firstAbsLine + scrollbackCount - n + rows / 2), scrollbackCount)
    }

    public func link(at id: UInt16) -> String? { id == 0 ? nil : links[Int(id)] }

    /// Texto de la pantalla activa (sin espacios finales): pruebas y accesibilidad.
    public var screenText: String { lines.map(Self.text(of:)).joined(separator: "\n") }
    public func rowText(_ y: Int) -> String { Self.text(of: lines[y]) }
    static func text(of line: Line) -> String {
        var s = ""
        for c in line.cells.prefix(line.contentCount) where c.flags.isDisjoint(with: [.spacer, .spacerHead]) { s += c.text }
        while s.last == " " { s.removeLast() }
        return s
    }

    // MARK: Escritura de caracteres

    @inline(__always) private var rowRight: Int { cur.x <= right ? right : cols - 1 }

    /// Deshace un carácter ancho partido por una escritura en [a, b).
    @inline(__always)
    private func splitWide(_ y: Int, _ a: Int, _ b: Int) {
        if a > 0, a < cols, lines[y].cells[a].flags.contains(.spacer) { clearHalf(y, a - 1) }
        if b < cols, lines[y].cells[b].flags.contains(.spacer) { clearHalf(y, b) }
    }
    private func clearHalf(_ y: Int, _ x: Int) {
        lines[y].cells[x].cp = 0
        lines[y].cells[x].flags.subtract([.wide, .spacer])
    }

    private func wrapLine() {
        lines[cur.y].wrapped = true
        cur.x = cur.x >= left ? left : 0
        cur.pendingWrap = false
        index()
    }

    /// Camino rápido: una tira de ASCII imprimible.
    func printASCII(_ p: UnsafePointer<UInt8>, _ count: Int) {
        if modes.insert || (shiftOut ? g1Special : g0Special) {
            for i in 0..<count { printScalar(UInt32(p[i])) }
            return
        }
        lastPrinted = UInt32(p[count - 1])
        var i = 0
        let pen = self.pen
        while i < count {
            if cur.pendingWrap && modes.autowrap { wrapLine() }
            let r = rowRight
            let x = cur.x, y = cur.y
            let n = min(count - i, r - x + 1)
            splitWide(y, x, x + n)
            lines[y].cells.withUnsafeMutableBufferPointer { buf in
                var c = pen
                for k in 0..<n { c.cp = UInt32(p[i + k]); buf[x + k] = c }
            }
            i += n
            if x + n > r { cur.x = r; cur.pendingWrap = true } else { cur.x = x + n }
        }
    }

    private static let decSpecial: [UInt32] = [
        0x25C6, 0x2592, 0x2409, 0x240C, 0x240D, 0x240A, 0xB0, 0xB1, 0x2424, 0x240B, 0x2518, 0x2510, 0x250C, 0x2514, 0x253C,
        0x23BA, 0x23BB, 0x2500, 0x23BC, 0x23BD, 0x251C, 0x2524, 0x2534, 0x252C, 0x2502, 0x2264, 0x2265, 0x3C0, 0x2260, 0xA3, 0xB7]

    func printScalar(_ input: UInt32) {
        var cp = input
        if cp < 0x80, shiftOut ? g1Special : g0Special {
            if cp == 0x5F { cp = 0x20 } else if cp >= 0x60, cp <= 0x7E { cp = Self.decSpecial[Int(cp - 0x60)] }
        }
        var width = Int(widths[Int(cp)])
        if cp >= 0x300, joinPrevious(cp, width) { return }
        if width == 0 { return }
        lastPrinted = cp
        if width == 2 && cols < 2 { width = 1; cp = 0xFFFD }

        if cur.pendingWrap && modes.autowrap { wrapLine() }
        if width == 2 && cur.x >= rowRight {
            guard modes.autowrap else { return }
            splitWide(cur.y, cur.x, cur.x + 1)
            var head = Cell(); head.bg = pen.bg; head.flags = .spacerHead
            lines[cur.y].cells[cur.x] = head
            wrapLine()
            if cur.x >= rowRight { return } // margen de una sola columna
        }
        let r = rowRight
        if modes.insert { insertCells(width) }
        let x = cur.x, y = cur.y
        splitWide(y, x, x + width)
        var c = pen
        c.cp = cp
        if width == 2 {
            c.flags.insert(.wide)
            lines[y].cells[x] = c
            c.cp = 0
            c.flags.remove(.wide); c.flags.insert(.spacer)
            lines[y].cells[x + 1] = c
        } else {
            lines[y].cells[x] = c
        }
        if x + width > r { cur.x = r; cur.pendingWrap = true } else { cur.x = x + width; cur.pendingWrap = false }
    }

    /// Une marcas combinantes, ZWJ, modificadores y banderas al grafema anterior.
    private func joinPrevious(_ cp: UInt32, _ width: Int) -> Bool {
        let isModifier = (0x1F3FB...0x1F3FF).contains(cp), isRegional = (0x1F1E6...0x1F1FF).contains(cp)
        var x = cur.pendingWrap ? cur.x : cur.x - 1
        guard x >= 0 else { return width == 0 }
        if lines[cur.y].cells[x].flags.contains(.spacer), x > 0 { x -= 1 }
        let prev = lines[cur.y].cells[x]
        guard prev.cp != 0 else { return width == 0 }

        if width != 0 {
            if isRegional {
                guard !prev.isCluster, (0x1F1E6...0x1F1FF).contains(prev.cp) else { return false }
            } else if isModifier {
                guard let s = prev.text.unicodeScalars.last, s.properties.isEmojiModifierBase else { return false }
            } else {
                guard prev.isCluster, prev.text.unicodeScalars.last?.value == 0x200D,
                      Unicode.Scalar(cp)?.properties.isEmoji == true else { return false }
            }
        }
        guard let scalar = Unicode.Scalar(cp) else { return true }
        var scalars = prev.text.unicodeScalars
        guard scalars.count < 32 else { return true } // evita grafemas patológicos
        scalars.append(scalar)
        guard let id = GraphemeTable.shared.intern(String(scalars)) else { return true }
        lines[cur.y].cells[x].cp = id

        // VS16 pide presentación emoji; una bandera necesita dos columnas.
        let widen = isRegional || (cp == 0xFE0F && scalars.first!.properties.isEmoji)
        if widen, !prev.flags.contains(.wide), !cur.pendingWrap, x + 1 == cur.x, cur.x <= rowRight {
            splitWide(cur.y, x + 1, x + 2)
            lines[cur.y].cells[x].flags.insert(.wide)
            var s = prev; s.cp = 0; s.flags.insert(.spacer)
            lines[cur.y].cells[x + 1] = s
            if cur.x == rowRight { cur.pendingWrap = true } else { cur.x += 1 }
        }
        return true
    }

    // MARK: Movimiento y desplazamiento

    func index() {
        if cur.y == bottom {
            if cur.x >= left && cur.x <= right { scrollUp(1) }
        } else if cur.y < rows - 1 { cur.y += 1 }
    }
    func reverseIndex() {
        if cur.y == top {
            if cur.x >= left && cur.x <= right { scrollDown(1, from: top) }
        } else if cur.y > 0 { cur.y -= 1 }
    }
    func lineFeed() {
        cur.pendingWrap = false
        index()
        if modes.newline { cur.x = 0 }
    }
    func carriageReturn() { cur.pendingWrap = false; cur.x = cur.x >= left ? left : 0 }
    func backspace() {
        if cur.pendingWrap && modes.reverseWrap { cur.pendingWrap = false; return }
        cur.pendingWrap = false
        if cur.x > (cur.x >= left ? left : 0) { cur.x -= 1 }
        else if modes.reverseWrap && modes.autowrap && cur.y > top { cur.y -= 1; cur.x = right }
    }
    func tab(_ n: Int = 1) {
        cur.pendingWrap = false
        for _ in 0..<min(n, cols) {
            let r = rowRight
            repeat { cur.x += 1 } while cur.x < r && !tabs[cur.x]
            cur.x = min(cur.x, r)
        }
    }
    func backTab(_ n: Int) {
        cur.pendingWrap = false
        for _ in 0..<min(n, cols) where cur.x > 0 { repeat { cur.x -= 1 } while cur.x > 0 && !tabs[cur.x] }
    }
    /// Coordenadas base 0, relativas a la región si DECOM está activo.
    func moveTo(x: Int? = nil, y: Int? = nil) {
        cur.pendingWrap = false
        if let x { cur.x = modes.origin ? min(max(left + x, left), right) : min(max(x, 0), cols - 1) }
        if let y { cur.y = modes.origin ? min(max(top + y, top), bottom) : min(max(y, 0), rows - 1) }
    }
    func moveBy(dx: Int = 0, dy: Int = 0) {
        cur.pendingWrap = false
        if dy < 0 { let lim = cur.y >= top ? top : 0; cur.y = max(lim, cur.y + dy) }
        if dy > 0 { let lim = cur.y <= bottom ? bottom : rows - 1; cur.y = min(lim, cur.y + dy) }
        if dx < 0 { let lim = cur.x >= left ? left : 0; cur.x = max(lim, cur.x + dx) }
        if dx > 0 { let lim = cur.x <= right ? right : cols - 1; cur.x = min(lim, cur.x + dx) }
    }

    var blank: Cell { var c = Cell(); c.bg = pen.bg; return c }
    private var fullWidth: Bool { left == 0 && right == cols - 1 }

    func scrollUp(_ count: Int) {
        let n = min(count, bottom - top + 1)
        guard n > 0 else { return }
        if fullWidth {
            let toHistory = top == 0 && !isAlt
            if !toHistory || bottom != rows - 1 { selection = nil }
            for _ in 0..<n {
                var old = lines.remove(at: top)
                if toHistory {
                    old.cells.withUnsafeBufferPointer { buf in
                        var m = buf.count
                        if !old.wrapped { while m > 0, buf[m - 1].isBlank { m -= 1 } }
                        history.append(Line(cells: Array(buf[0..<m]), wrapped: old.wrapped))
                    }
                    if viewOffset > 0 { viewOffset = min(viewOffset + 1, history.count) }
                }
                reset(&old)
                lines.insert(old, at: bottom)
            }
        } else {
            selection = nil
            shiftRegion(from: top, by: n)
        }
    }
    func scrollDown(_ count: Int, from start: Int) {
        let n = min(count, bottom - start + 1)
        guard n > 0 else { return }
        selection = nil
        if fullWidth {
            for _ in 0..<n {
                var old = lines.remove(at: bottom)
                reset(&old)
                lines.insert(old, at: start)
            }
        } else { shiftRegion(from: start, by: -n) }
    }
    private func reset(_ line: inout Line) {
        line.wrapped = false
        let b = blank
        line.cells.withUnsafeMutableBufferPointer { for i in $0.indices { $0[i] = b } }
    }
    /// Desplaza solo las columnas entre márgenes. n > 0 sube, n < 0 baja.
    private func shiftRegion(from start: Int, by n: Int) {
        let ys = n > 0 ? Array(start...bottom) : Array((start...bottom).reversed())
        for y in ys {
            splitWide(y, left, right + 1)
            let src = y + n
            if src >= start && src <= bottom {
                splitWide(src, left, right + 1)
                lines[y].cells.replaceSubrange(left...right, with: lines[src].cells[left...right])
            } else { fill(y, left, right + 1) }
        }
    }
    func deleteLines(_ count: Int) {
        guard cur.y >= top, cur.y <= bottom, cur.x >= left, cur.x <= right else { return }
        cur.pendingWrap = false
        let n = min(count, bottom - cur.y + 1)
        selection = nil
        if fullWidth {
            for _ in 0..<n {
                var old = lines.remove(at: cur.y)
                reset(&old)
                lines.insert(old, at: bottom)
            }
        } else { shiftRegion(from: cur.y, by: n) }
        cur.x = left
    }
    func insertLines(_ n: Int) {
        guard cur.y >= top, cur.y <= bottom, cur.x >= left, cur.x <= right else { return }
        cur.pendingWrap = false
        scrollDown(n, from: cur.y)
        cur.x = left
    }

    // MARK: Borrado y edición

    func fill(_ y: Int, _ a: Int, _ b: Int) {
        guard a < b else { return }
        splitWide(y, a, b)
        let c = blank
        lines[y].cells.withUnsafeMutableBufferPointer { for x in a..<b { $0[x] = c } }
        if b == cols { lines[y].wrapped = false }
    }
    func eraseDisplay(_ mode: Int) {
        cur.pendingWrap = false
        switch mode {
        case 0: fill(cur.y, cur.x, cols); for y in (cur.y + 1)..<max(cur.y + 1, rows) { fill(y, 0, cols) }
        case 1: for y in 0..<cur.y { fill(y, 0, cols) }; fill(cur.y, 0, cur.x + 1)
        case 2: selection = nil; for y in 0..<rows { fill(y, 0, cols) }
        case 3: if !isAlt { clearScrollback() }
        default: break
        }
    }
    func eraseLine(_ mode: Int) {
        cur.pendingWrap = false
        switch mode {
        case 0: fill(cur.y, cur.x, cols)
        case 1: fill(cur.y, 0, cur.x + 1)
        case 2: fill(cur.y, 0, cols)
        default: break
        }
    }
    func eraseChars(_ n: Int) { cur.pendingWrap = false; fill(cur.y, cur.x, min(cols, cur.x + n)) }
    func insertCells(_ count: Int) {
        guard cur.x >= left, cur.x <= right else { return }
        cur.pendingWrap = false
        let n = min(count, right - cur.x + 1), y = cur.y
        splitWide(y, cur.x, right + 1)
        splitWide(y, right + 1 - n, right + 1)
        let b = blank, x = cur.x
        lines[y].cells.withUnsafeMutableBufferPointer { buf in
            for i in stride(from: right, through: x, by: -1) { buf[i] = i - n >= x ? buf[i - n] : b }
        }
    }
    func deleteCells(_ count: Int) {
        guard cur.x >= left, cur.x <= right else { return }
        cur.pendingWrap = false
        let n = min(count, right - cur.x + 1), y = cur.y
        splitWide(y, cur.x, right + 1)
        splitWide(y, cur.x, cur.x + n)
        let b = blank, x = cur.x
        lines[y].cells.withUnsafeMutableBufferPointer { buf in
            for i in x...right { buf[i] = i + n <= right ? buf[i + n] : b }
        }
        lines[y].wrapped = false
    }
    public func clearScrollback() { selection = nil; history.clear(); viewOffset = 0 }

    /// ⌘K: borra historial y pantalla, conservando la línea del cursor.
    public func clearAll() {
        guard !isAlt else { return }
        clearScrollback()
        // Una línea de entrada puede ocupar varias filas.
        var first = cur.y
        while first > 0, lines[first - 1].wrapped { first -= 1 }
        for _ in 0..<first { lines.removeFirst(); lines.append(Line(cols: cols)) }
        cur.y -= first
    }

    // MARK: Estado

    func saveCursor() {
        saved = SavedCursor(cursor: cur, pen: pen, origin: modes.origin, g0: g0Special, g1: g1Special, shiftOut: shiftOut)
    }
    func restoreCursor() {
        cur = saved.cursor; pen = saved.pen; modes.origin = saved.origin
        g0Special = saved.g0; g1Special = saved.g1; shiftOut = saved.shiftOut
        cur.x = min(cur.x, cols - 1); cur.y = min(cur.y, rows - 1)
        if cur.x < right { cur.pendingWrap = false }
    }
    func switchScreen(alt: Bool, clear: Bool) {
        if alt != isAlt {
            swap(&lines, &otherLines); swap(&saved, &otherSaved); swap(&kittyStack, &otherKittyStack)
            isAlt = alt
            selection = nil; viewOffset = 0
        }
        if clear { for y in 0..<rows { fill(y, 0, cols) } }
    }
    func setSync(_ on: Bool) { modes.syncOutput = on; syncStarted = on ? Date() : nil }

    func softReset() {
        let m = modes
        modes = Modes()
        modes.mouse = m.mouse; modes.mouseFormat = m.mouseFormat; modes.bracketedPaste = m.bracketedPaste
        modes.focusEvents = m.focusEvents; modes.reverseVideo = m.reverseVideo
        pen = Cell(); top = 0; bottom = rows - 1; left = 0; right = cols - 1
        g0Special = false; g1Special = false; shiftOut = false
        saved = SavedCursor(); kittyStack = [0]; syncStarted = nil
        cur.pendingWrap = false
        cursorShape = defaultCursorShape; cursorBlink = defaultCursorBlink
    }
    public func fullReset() {
        switchScreen(alt: false, clear: false)
        softReset()
        modes = Modes()
        cur = Cursor(); otherSaved = SavedCursor(); otherKittyStack = [0]
        tabs = Self.defaultTabs(cols)
        colors = baseColors
        selection = nil; titleStack = []
        for y in 0..<rows { fill(y, 0, cols); fillOther(y) }
        clearScrollback()
        emit(.colorsChanged)
    }
    private func fillOther(_ y: Int) { otherLines[y] = Line(cols: cols) }

    // MARK: Redimensionar

    public func resize(cols newCols: Int, rows newRows: Int) {
        let nc = max(1, newCols), nr = max(1, newRows)
        guard nc != cols || nr != rows else { return }
        selection = nil
        if isAlt {
            // El cursor de la principal vive en su cursor guardado (1049).
            otherLines = reflow(otherLines, cursor: &otherSaved.cursor, cols: nc, rows: nr)
            lines = crop(lines, cursor: &cur, cols: nc, rows: nr)
        } else {
            lines = reflow(lines, cursor: &cur, cols: nc, rows: nr)
            otherLines = (0..<nr).map { _ in Line(cols: nc) }
        }
        if nc != cols {
            let old = tabs.count
            if nc > old { tabs += (old..<nc).map { $0 % 8 == 0 } } else { tabs.removeLast(old - nc) }
        }
        cols = nc; rows = nr
        top = 0; bottom = nr - 1; left = 0; right = nc - 1
        saved.cursor.x = min(saved.cursor.x, nc - 1); saved.cursor.y = min(saved.cursor.y, nr - 1)
        viewOffset = min(viewOffset, scrollbackCount)
        if modes.inBandResize { reportSize() }
    }
    func reportSize() {
        respond("\u{1b}[48;\(rows);\(cols);\(rows * cellPixelSize.h);\(cols * cellPixelSize.w)t")
    }

    private func crop(_ src: [Line], cursor: inout Cursor, cols nc: Int, rows nr: Int) -> [Line] {
        var out = src
        if cursor.y >= nr { let cut = cursor.y - nr + 1; out.removeFirst(cut); cursor.y -= cut }
        if out.count > nr { out.removeLast(out.count - nr) }
        for i in out.indices {
            out[i].pad(to: nc)
            if out[i].cells.count > nc {
                out[i].cells.removeLast(out[i].cells.count - nc)
                if out[i].cells[nc - 1].flags.contains(.wide) { out[i].cells[nc - 1] = Cell() }
            }
            out[i].wrapped = false
        }
        while out.count < nr { out.append(Line(cols: nc)) }
        cursor.x = min(cursor.x, nc - 1); cursor.pendingWrap = false
        return out
    }

    /// Recompone historial + pantalla al nuevo ancho uniendo las líneas con salto automático.
    private func reflow(_ screen: [Line], cursor: inout Cursor, cols nc: Int, rows nr: Int) -> [Line] {
        let hist = history.count
        let cursorRow = hist + min(cursor.y, screen.count - 1)
        var last = screen.count - 1
        while last > cursor.y, screen[last].contentCount == 0 { last -= 1 }
        let total = hist + last + 1

        var out: [Line] = []
        out.reserveCapacity(total)
        var newX = 0, newRow = 0
        var i = 0
        while i < total {
            // Une una línea lógica.
            var logical: [Cell] = []
            var cursorAt: Int?
            var wrapped = true
            while wrapped && i < total {
                let l = i < hist ? history[i] : screen[i - hist]
                wrapped = l.wrapped
                var n = wrapped ? l.cells.count : l.contentCount
                if wrapped, n > 0, l.cells[n - 1].flags.contains(.spacerHead) { n -= 1 }
                if i == cursorRow {
                    cursorAt = logical.count + cursor.x + (cursor.pendingWrap ? 1 : 0)
                }
                logical.append(contentsOf: l.cells.prefix(n))
                i += 1
            }
            if let c = cursorAt, logical.count < c { logical.append(contentsOf: repeatElement(Cell(), count: c - logical.count)) }
            // Reparte al nuevo ancho.
            var p = 0
            repeat {
                var end = min(p + nc, logical.count)
                var row = Array(logical[p..<end])
                if end < logical.count || row.count == nc, let lastCell = row.last, lastCell.flags.contains(.wide) {
                    if nc < 2 { row[row.count - 1] = Cell() } else {
                        end -= 1
                        row[row.count - 1] = Cell(); row[row.count - 1].flags = .spacerHead
                    }
                }
                if let c = cursorAt, c >= p, c < end || end == logical.count {
                    newX = c - p; newRow = out.count
                }
                p = end
                out.append(Line(cells: row, wrapped: p < logical.count))
            } while p < logical.count
        }
        cursor.pendingWrap = false
        if newX >= nc { newX = nc - 1; cursor.pendingWrap = true }

        // Mantiene el cursor dentro de la pantalla.
        let start = max(0, min(out.count - nr, newRow))
        var rebuilt = Scrollback(limit: history.limit, dropped: history.dropped)
        for l in out[0..<start] { rebuilt.append(l) }
        history = rebuilt
        var result = Array(out[start..<min(out.count, start + nr)])
        for i in result.indices { result[i].pad(to: nc) }
        while result.count < nr { result.append(Line(cols: nc)) }
        cursor.x = newX; cursor.y = newRow - start
        return result
    }
}
