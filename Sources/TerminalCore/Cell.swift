import AntBridge

public struct CellFlags: OptionSet {
    public let rawValue: UInt16
    @inlinable public init(rawValue: UInt16) { self.rawValue = rawValue }
    @inlinable public static var bold: CellFlags { CellFlags(rawValue: 1 << 0) }
    @inlinable public static var faint: CellFlags { CellFlags(rawValue: 1 << 1) }
    @inlinable public static var italic: CellFlags { CellFlags(rawValue: 1 << 2) }
    @inlinable public static var blink: CellFlags { CellFlags(rawValue: 1 << 3) }
    @inlinable public static var inverse: CellFlags { CellFlags(rawValue: 1 << 4) }
    @inlinable public static var invisible: CellFlags { CellFlags(rawValue: 1 << 5) }
    @inlinable public static var strike: CellFlags { CellFlags(rawValue: 1 << 6) }
    @inlinable public static var overline: CellFlags { CellFlags(rawValue: 1 << 7) }
    /// Primera mitad de un carácter ancho.
    @inlinable public static var wide: CellFlags { CellFlags(rawValue: 1 << 8) }
    /// Segunda mitad de un carácter ancho.
    @inlinable public static var spacer: CellFlags { CellFlags(rawValue: 1 << 9) }
    /// Hueco al final de línea porque el carácter ancho no cabía.
    @inlinable public static var spacerHead: CellFlags { CellFlags(rawValue: 1 << 13) }

    /// 0 nada, 1 simple, 2 doble, 3 ondulado, 4 punteado, 5 discontinuo.
    @inlinable public var underline: Int { Int((rawValue >> 10) & 7) }
}

/// Color compacto: 0 = por defecto, 0x01_0000NN = paleta, 0x02_RRGGBB = directo.
public enum PackedColor {
    public static let none: UInt32 = 0
    @inlinable public static func indexed(_ i: Int) -> UInt32 { 0x0100_0000 | UInt32(i & 0xFF) }
    @inlinable public static func rgb(_ r: Int, _ g: Int, _ b: Int) -> UInt32 {
        0x0200_0000 | UInt32(r & 0xFF) << 16 | UInt32(g & 0xFF) << 8 | UInt32(b & 0xFF)
    }
}

/// Misma disposición en memoria que `AntCell`: las celdas se copian en bloque.
public struct Cell: Equatable {
    /// Escalar Unicode, 0 si está vacía, o un grupo de varios escalares (`isCluster`).
    public var cp: UInt32 = 0
    public var fg: UInt32 = 0
    public var bg: UInt32 = 0
    public var ul: UInt32 = 0
    public var flags: CellFlags = []
    public var link: UInt16 = 0
    public init() {}

    @inlinable public var isCluster: Bool { cp & 0x8000_0000 != 0 }
    public var text: String { cp == 0 ? " " : string(ant_cell_text(cp))! }

    private static let sameLayout = MemoryLayout<Cell>.stride == MemoryLayout<AntCell>.stride
        && MemoryLayout<Cell>.offset(of: \.ul) == MemoryLayout<AntCell>.offset(of: \.ul)
        && MemoryLayout<Cell>.offset(of: \.flags) == MemoryLayout<AntCell>.offset(of: \.flags)
        && MemoryLayout<Cell>.offset(of: \.link) == MemoryLayout<AntCell>.offset(of: \.link)
    /// Copia un bloque de `AntCell`, aunque no esté alineado.
    static func array(_ p: UnsafeRawBufferPointer) -> [Cell] {
        precondition(sameLayout, "Cell y AntCell difieren")
        return Array(unsafeUninitializedCapacity: p.count / MemoryLayout<Cell>.stride) { out, n in
            UnsafeMutableRawBufferPointer(out).copyMemory(from: p)
            n = p.count / MemoryLayout<Cell>.stride
        }
    }
}

public struct Line {
    public var cells: [Cell]
    /// La línea continúa en la siguiente (salto automático, no un LF).
    public var wrapped: Bool

    init(_ p: UnsafePointer<AntCell>, count: Int, wrapped: Bool) {
        cells = Cell.array(UnsafeRawBufferPointer(start: p, count: count * MemoryLayout<AntCell>.stride))
        self.wrapped = wrapped
    }
}
