import AntBridge
import Foundation

// Pareja de rust/core/src/layout.rs y card_view.rs. Alturas en píxeles físicos desde el borde superior de la rejilla.

/// Una fila visible, quizá cortada por un borde. La celda `col`, de [from, to), se dibuja en `(col - from) * ancho`.
public struct RowSpot: Equatable {
    public var line: Int, y: Int, from: Int, to: Int
}
public enum CardState: Int { case loose, writing, running, done }
/// Tarjeta de la que se ve algo, aunque solo sea su marco; `top` y `bottom` pueden quedar fuera de la vista.
public struct Frame: Equatable {
    public var card: UInt32
    public var top: Int, bottom: Int
    /// `y` de la cabecera, si se ve.
    public var header: Int?
    public var state: CardState
    public var status: Int?
    /// Terminó mal: ni interrumpida ni suspendida.
    public var failed: Bool
    /// Puede faltarle salida: no se ofrece copiarla.
    public var incomplete: Bool
}
public struct Layout {
    public var rows: [RowSpot]
    public var frames: [Frame]
    /// Columna dibujada e `y`. Solo al final del todo.
    public var cursor: (x: Int, y: Int)?
    /// Píxeles por encima de la vista y alto total. nil al final del todo.
    public var scroll: (above: Int, total: Int)?

    init(_ r: inout Reader) {
        rows = r.list { RowSpot(line: $0.int(), y: $0.int(), from: $0.int(), to: $0.int()) }
        frames = r.list {
            Frame(card: UInt32($0.int()), top: $0.int(), bottom: $0.int(), header: $0.opt { $0.int() }, state: CardState(rawValue: $0.int())!,
                  status: $0.opt { $0.int() }, failed: $0.bool(), incomplete: $0.bool())
        }
        cursor = r.opt { ($0.int(), $0.int()) }
        scroll = r.opt { ($0.int(), $0.int()) }
    }
}
public enum Hit: Equatable {
    case cell(GridPoint)
    case header(card: UInt32, col: Int)
    /// Entre tarjetas o debajo de la última fila: la celda más cercana.
    case gap(GridPoint)
}
public enum CardAction: UInt8 { case copyCommand, copyOutput, `repeat`, copyAll }
/// Columnas [from, to) de un botón dentro de la cabecera.
public struct Button: Equatable {
    public var action: CardAction
    public var from: Int, to: Int
    /// Los que no se pueden usar conservan su sitio.
    public var enabled: Bool
}
/// Una fila de `cols` celdas.
public struct Header {
    public var cells: [Cell]
    public var buttons: [Button]
}

extension Terminal {
    /// Alto de la celda, de la cabecera y de la separación entre tarjetas.
    public func setMetrics(cell: Int, header: Int, gap: Int) {
        ant_term_set_metrics(ptr, Int32(clamping: cell), Int32(clamping: header), Int32(clamping: gap))
    }
    public func layout() -> Layout { var r = Reader(ant_term_layout(ptr)); return Layout(&r) }
    /// Lo que hay en un punto. `col` es la columna dibujada; fuera de la rejilla cuenta el borde más cercano.
    public func hit(col: Int, y: Int) -> Hit {
        let h = ant_term_hit(ptr, max(0, col), Int32(clamping: y)), p = GridPoint(line: Int(h.line), col: Int(h.col))
        return h.kind == 0 ? .cell(p) : h.kind == 1 ? .header(card: h.card, col: p.col) : .gap(p)
    }
    /// Columna y fila de la pantalla más cercanas a un punto, para el ratón de los programas.
    public func screenCell(col: Int, y: Int) -> (x: Int, y: Int) {
        var x = 0, row = 0
        ant_term_screen_cell(ptr, max(0, col), Int32(clamping: y), &x, &row)
        return (x, row)
    }
    /// Columna dibujada e `y` que tendrá el cursor al volver al final.
    public var cursorAtEnd: (x: Int, y: Int) {
        var x: Int32 = 0, y: Int32 = 0
        ant_term_cursor_at_end(ptr, &x, &y)
        return (Int(x), Int(y))
    }
    /// Mueve la vista; positivo, hacia lo antiguo.
    public func scroll(px: Int) { ant_term_scroll_px(ptr, Int64(px)) }
    public var atBottom: Bool { ant_term_at_bottom(ptr) }
    /// Al terminar de mover la vista: si solo fue un roce o queda a menos de una fila, hay que volver al final.
    public var shouldFollow: Bool { ant_term_should_follow(ptr) }
    /// Lo que se ve se eligió a propósito: ya no cuenta como un roce.
    public func keepView() { ant_term_keep_view(ptr) }

    // MARK: Tarjetas

    /// Acepta las marcas del shell que lleven esta clave. En una sesión lo hace el motor.
    package func enableCards(key: String) { key.lend { ant_term_enable_cards(ptr, $0, $1) } }
    public func setCardsVisible(_ on: Bool) { ant_term_set_cards_visible(ptr, on) }
    /// false también en la vista clásica y en la pantalla alternativa.
    public var cardsActive: Bool { ant_term_cards_active(ptr) }
    /// nil si la tarjeta no lleva cabecera.
    public func cardHeader(_ id: UInt32, buttons: Bool) -> Header? {
        let b = ant_term_card_header(ptr, id, buttons)
        guard b.ptr != nil else { return nil }
        var r = Reader(b)
        return Header(cells: r.raw().withUnsafeBytes(Cell.array),
                      buttons: r.list { Button(action: CardAction(rawValue: UInt8($0.int()))!, from: $0.int(), to: $0.int(), enabled: $0.bool()) })
    }
    /// Texto que copia o escribe una acción; nil si no hay nada.
    public func cardText(_ id: UInt32, _ action: CardAction) -> String? { string(ant_term_card_text(ptr, id, action.rawValue)) }
    public func canRepeat(_ id: UInt32) -> Bool { ant_term_can_repeat(ptr, id) }
    /// Tarjeta a `delta` puestos; nil está detrás de la última.
    public func stepCard(from: UInt32?, by delta: Int) -> UInt32? {
        let id = ant_term_step_card(ptr, from.map(Int64.init) ?? -1, delta)
        return id < 0 ? nil : UInt32(id)
    }
    public func revealCard(_ id: UInt32) { ant_term_reveal_card(ptr, id) }
    /// Cuánto falta para que cambie el tiempo de la tarjeta en marcha.
    public var nextTick: TimeInterval? { let s = ant_term_next_tick(ptr); return s < 0 ? nil : s }
    /// Texto de la pantalla con las cabeceras, para lectores de pantalla.
    public var accessibleText: String { string(ant_term_accessible_text(ptr))! }
}
