import AntBridge

public struct GridPoint: Comparable, Equatable {
    /// Línea absoluta (estable aunque el historial avance) y columna.
    public var line: Int, col: Int
    public init(line: Int, col: Int) { self.line = line; self.col = col }
    public static func < (a: GridPoint, b: GridPoint) -> Bool { (a.line, a.col) < (b.line, b.col) }
}

/// Selección inclusiva entre dos celdas.
public struct Selection: Equatable {
    public var anchor: GridPoint, head: GridPoint
    public var rectangular: Bool
    public init(anchor: GridPoint, head: GridPoint, rectangular: Bool = false) {
        self.anchor = anchor; self.head = head; self.rectangular = rectangular
    }
    public var start: GridPoint { min(anchor, head) }
    public var end: GridPoint { max(anchor, head) }

    /// Columnas seleccionadas en una línea.
    public func columns(line: Int, cols: Int) -> ClosedRange<Int>? {
        let s = start, e = end
        guard line >= s.line, line <= e.line else { return nil }
        if rectangular { return min(anchor.col, head.col)...max(anchor.col, head.col) }
        let a = line == s.line ? s.col : 0, b = line == e.line ? e.col : cols - 1
        return a <= b ? a...b : nil
    }

    init(_ s: AntSelection) {
        self.init(anchor: GridPoint(line: Int(s.anchor_line), col: Int(s.anchor_col)),
                  head: GridPoint(line: Int(s.head_line), col: Int(s.head_col)), rectangular: s.rectangular)
    }
    var c: AntSelection {
        AntSelection(anchor_line: Int64(anchor.line), anchor_col: Int64(anchor.col), head_line: Int64(head.line), head_col: Int64(head.col),
                     rectangular: rectangular)
    }
}

public struct SearchMatch: Equatable { public var start: GridPoint, end: GridPoint }
