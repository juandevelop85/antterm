import AntBridge
import Foundation

public enum TerminalEvent: Equatable {
    case title(String)
    case bell
    case clipboard(String)
    case workingDirectory(String)
    case colorsChanged

    init(_ kind: UInt8, _ p: UnsafePointer<UInt8>, _ n: Int) {
        let s = String(decoding: UnsafeBufferPointer(start: p, count: n), as: UTF8.self)
        switch kind {
        case 0: self = .title(s)
        case 1: self = .bell
        case 2: self = .clipboard(s)
        case 3: self = .workingDirectory(s)
        default: self = .colorsChanged
        }
    }
}

public enum CursorShape: String {
    case block, underline, bar
    private static let all: [CursorShape] = [.block, .underline, .bar] // orden de Rust
    init(_ i: Int) { self = Self.all[i] }
    var index: UInt8 { UInt8(Self.all.firstIndex(of: self)!) }
}
public enum MouseMode: Int { case off = 0, x10 = 9, normal = 1000, button = 1002, any = 1003 }
public enum MouseFormat: UInt8 { case legacy, utf8, sgr, urxvt, sgrPixels }

public struct Modes {
    public let appCursor, appKeypad, reverseVideo, origin, autowrap, cursorVisible, reverseWrap, lrMargins: Bool
    public let insert, newline, bracketedPaste, focusEvents, altScroll, syncOutput, inBandResize, colorSchemeReports: Bool
    public let mouse: MouseMode
    public let mouseFormat: MouseFormat

    init(_ s: AntState) {
        func on(_ i: Int) -> Bool { s.modes & (1 << i) != 0 }
        appCursor = on(0); appKeypad = on(1); reverseVideo = on(2); origin = on(3); autowrap = on(4); cursorVisible = on(5)
        reverseWrap = on(6); lrMargins = on(7); insert = on(8); newline = on(9); bracketedPaste = on(10); focusEvents = on(11)
        altScroll = on(12); syncOutput = on(13); inBandResize = on(14); colorSchemeReports = on(15)
        mouse = MouseMode(rawValue: Int(s.mouse))!; mouseFormat = MouseFormat(rawValue: s.mouse_format)!
    }
}

public struct ColorScheme: Equatable {
    public var foreground: UInt32
    public var background: UInt32
    public var cursor: UInt32?
    public var palette: [UInt32]

    init(_ t: OpaquePointer, base: Bool) {
        var c = AntColors()
        ant_term_colors(t, base, &c)
        foreground = c.foreground; background = c.background; cursor = c.has_cursor ? c.cursor : nil
        palette = withUnsafeBytes(of: &c.palette) { Array($0.bindMemory(to: UInt32.self)) }
    }
    init(_ r: inout Reader) {
        foreground = UInt32(r.int()); background = UInt32(r.int()); cursor = r.opt { UInt32($0.int()) }
        palette = r.list { UInt32($0.int()) }
    }
    var c: AntColors {
        var c = AntColors()
        c.foreground = foreground; c.background = background; c.cursor = cursor ?? 0; c.has_cursor = cursor != nil
        withUnsafeMutableBytes(of: &c.palette) { p in palette.withUnsafeBytes { p.copyMemory(from: UnsafeRawBufferPointer(rebasing: $0.prefix(p.count))) } }
        return c
    }
}

/// Emulador VT del motor en Rust. No es seguro entre hilos: `Session` lo protege con un cerrojo.
public final class Terminal {
    let ptr: OpaquePointer
    private let owned: Bool

    public init(cols: Int = 80, rows: Int = 24, scrollback: Int = 10_000) {
        ptr = ant_term_new(max(1, cols), max(1, rows), max(0, scrollback)); owned = true
    }
    /// Terminal que pertenece a una sesión.
    init(borrowing p: OpaquePointer) { ptr = p; owned = false }
    deinit { if owned { ant_term_free(ptr) } }

    // MARK: Estado

    private var state: AntState { ant_term_state(ptr) }
    public var cols: Int { Int(state.cols) }
    public var rows: Int { Int(state.rows) }
    public var modes: Modes { Modes(state) }
    public var title: String { string(ant_term_title(ptr))! }
    public var isAlt: Bool { state.is_alt }
    public var cursorX: Int { Int(state.cursor_x) }
    public var cursorY: Int { Int(state.cursor_y) }
    public var cursorShape: CursorShape { CursorShape(Int(state.cursor_shape)) }
    public var cursorBlink: Bool { state.cursor_blink }
    public var kittyFlags: Int { Int(state.kitty_flags) }
    /// Cambiar la forma o el parpadeo por defecto también los aplica.
    public var defaultCursorShape: CursorShape {
        get { CursorShape(Int(state.default_shape)) }
        set { ant_term_set_cursor(ptr, newValue.index, state.default_blink) }
    }
    public var defaultCursorBlink: Bool {
        get { state.default_blink }
        set { ant_term_set_cursor(ptr, state.default_shape, newValue) }
    }
    /// Colores configurados y colores efectivos (los programas pueden cambiarlos con OSC).
    public var baseColors: ColorScheme {
        get { ColorScheme(ptr, base: true) }
        set { withUnsafePointer(to: newValue.c) { ant_term_set_colors(ptr, $0) } }
    }
    public var colors: ColorScheme { ColorScheme(ptr, base: false) }
    /// Tamaño de celda en píxeles para informes; lo fija la vista.
    public var cellPixelSize: (w: Int, h: Int) {
        get { let s = state; return (Int(s.cell_w), Int(s.cell_h)) }
        set { ant_term_set_cell(ptr, max(0, newValue.w), max(0, newValue.h)) }
    }
    public var selection: Selection? {
        get { let s = state; return s.has_selection ? Selection(s.selection) : nil }
        set { if let s = newValue { withUnsafePointer(to: s.c) { ant_term_set_selection(ptr, $0) } } else { ant_term_set_selection(ptr, nil) } }
    }
    public var syncStarted: Date? { let ms = state.sync_ms; return ms < 0 ? nil : Date(timeIntervalSinceNow: -Double(ms) / 1000) }

    /// Líneas que la vista está desplazada hacia arriba en el historial.
    public var viewOffset: Int { Int(state.view_offset) }
    public var scrollbackCount: Int { Int(state.scrollback) }
    /// Número absoluto de la primera línea conservada.
    public var firstAbsLine: Int { Int(state.first_abs) }
    public var totalLines: Int { let s = state; return Int(s.scrollback + s.rows) }
    /// Línea absoluta de la primera fila visible.
    public var viewTopAbs: Int { let s = state; return Int(s.first_abs + s.scrollback - s.view_offset) }

    public func line(abs n: Int) -> Line? {
        var count = 0, wrapped = false
        return ant_term_line(ptr, Int64(n), &count, &wrapped).map { Line($0, count: count, wrapped: wrapped) }
    }
    public func link(at id: UInt16) -> String? { string(ant_term_link(ptr, id)) }
    /// Texto de la pantalla activa (sin espacios finales): pruebas y accesibilidad.
    public var screenText: String { string(ant_term_screen_text(ptr))! }
    public func rowText(_ y: Int) -> String { string(ant_term_row_text(ptr, y))! }

    // MARK: Cambios

    public func feed(_ s: String) { s.lend { ant_term_feed(ptr, $0, $1) } }
    public func feed(_ b: [UInt8]) { ant_term_feed(ptr, b, b.count) }
    public func resize(cols: Int, rows: Int) { ant_term_resize(ptr, max(1, cols), max(1, rows)) }
    public func scrollView(by delta: Int) { ant_term_scroll(ptr, delta) }
    public func scrollToBottom() { ant_term_scroll_bottom(ptr) }
    public func reveal(abs n: Int) { ant_term_reveal(ptr, Int64(n)) }
    /// Borra historial y pantalla, conservando la línea del cursor.
    public func clearAll() { ant_term_clear(ptr) }
    public func fullReset() { ant_term_reset(ptr) }
    public func reportColorScheme() { ant_term_report_color_scheme(ptr) }
    public func takeResponses() -> [UInt8] { bytes(ant_term_responses(ptr))! }
    public func takeEvents() -> [TerminalEvent] {
        var out: [TerminalEvent] = []
        withUnsafeMutablePointer(to: &out) { out in
            ant_term_events(ptr, out) { ctx, kind, p, n in
                ctx.assumingMemoryBound(to: [TerminalEvent].self).pointee.append(TerminalEvent(kind, p, n))
            }
        }
        return out
    }

    // MARK: Selección y búsqueda

    public func wordSelection(at p: GridPoint) -> Selection { Selection(ant_term_word(ptr, Int64(p.line), Int64(p.col))) }
    public func lineSelection(at p: GridPoint) -> Selection { Selection(ant_term_logical_line(ptr, Int64(p.line), Int64(p.col))) }
    public func selectAll() { ant_term_select_all(ptr) }
    /// Columnas seleccionadas de una línea. Un rectángulo lo es en lo que se ve, con los prompts ocultos.
    public func columns(of s: Selection, line: Int) -> ClosedRange<Int>? {
        var a = 0, b = 0
        return withUnsafePointer(to: s.c) { ant_term_selected_columns(ptr, $0, Int64(line), &a, &b) } ? a...b : nil
    }
    public func text(in s: Selection) -> String { withUnsafePointer(to: s.c) { string(ant_term_text_in(ptr, $0))! } }
    public var selectedText: String? { string(ant_term_selected_text(ptr)) }
    /// URL bajo un punto: OSC 8 o texto con esquema http/https/file/mailto.
    public func url(at p: GridPoint) -> String? { string(ant_term_url(ptr, Int64(p.line), Int64(p.col))) }
    /// Búsqueda sin distinguir mayúsculas en todo el historial, de arriba abajo.
    public func search(_ query: String) -> [SearchMatch] {
        var r = Reader(query.lend { ant_term_search(ptr, $0, $1) })
        return r.list { SearchMatch(start: GridPoint(line: $0.int(), col: $0.int()), end: GridPoint(line: $0.int(), col: $0.int())) }
    }
}

public let antVersion = string(ant_version())!
public func luminance(_ c: UInt32) -> Double { ant_luminance(c) }
