import Foundation

public struct CellFlags: OptionSet {
    public let rawValue: UInt16
    @inlinable public init(rawValue: UInt16) { self.rawValue = rawValue }
    public static let bold = CellFlags(rawValue: 1 << 0)
    public static let faint = CellFlags(rawValue: 1 << 1)
    public static let italic = CellFlags(rawValue: 1 << 2)
    public static let blink = CellFlags(rawValue: 1 << 3)
    public static let inverse = CellFlags(rawValue: 1 << 4)
    public static let invisible = CellFlags(rawValue: 1 << 5)
    public static let strike = CellFlags(rawValue: 1 << 6)
    public static let overline = CellFlags(rawValue: 1 << 7)
    /// Primera mitad de un carácter ancho.
    public static let wide = CellFlags(rawValue: 1 << 8)
    /// Segunda mitad de un carácter ancho.
    public static let spacer = CellFlags(rawValue: 1 << 9)
    /// Hueco al final de línea porque el carácter ancho no cabía.
    public static let spacerHead = CellFlags(rawValue: 1 << 13)

    /// 0 nada, 1 simple, 2 doble, 3 ondulado, 4 punteado, 5 discontinuo.
    @inlinable public var underline: Int { Int((rawValue >> 10) & 7) }
    @inlinable public func withUnderline(_ style: Int) -> CellFlags {
        CellFlags(rawValue: (rawValue & ~(7 << 10)) | UInt16(style & 7) << 10)
    }
}

/// Color compacto: 0 = por defecto, 0x01_0000NN = paleta, 0x02_RRGGBB = directo.
public enum PackedColor {
    public static let none: UInt32 = 0
    @inlinable public static func indexed(_ i: Int) -> UInt32 { 0x0100_0000 | UInt32(i & 0xFF) }
    @inlinable public static func rgb(_ r: Int, _ g: Int, _ b: Int) -> UInt32 {
        0x0200_0000 | UInt32(r & 0xFF) << 16 | UInt32(g & 0xFF) << 8 | UInt32(b & 0xFF)
    }
}

public struct Cell: Equatable {
    /// Escalar Unicode, 0 si está vacía, o `clusterBit | índice` en `GraphemeTable`.
    public var cp: UInt32 = 0
    public var fg: UInt32 = 0
    public var bg: UInt32 = 0
    public var ul: UInt32 = 0
    public var flags: CellFlags = []
    public var link: UInt16 = 0
    public init() {}

    @inlinable public static var clusterBit: UInt32 { 0x8000_0000 }
    @inlinable public var isCluster: Bool { cp & Cell.clusterBit != 0 }

    public var text: String {
        if cp == 0 { return " " }
        if isCluster { return GraphemeTable.shared[cp] }
        return Unicode.Scalar(cp).map { String(Character($0)) } ?? "\u{FFFD}"
    }
    /// Vacía y sin estilo visible: se puede recortar del final de línea.
    var isBlank: Bool { (cp == 0 || cp == 32) && bg == 0 && flags.rawValue & ~(CellFlags.spacerHead.rawValue) == 0 && link == 0 }
}

/// Grupos de varios escalares (acentos combinados, emoji ZWJ…) internados globalmente.
public final class GraphemeTable {
    public static let shared = GraphemeTable()
    private var strings: [String] = []
    private var index: [String: UInt32] = [:]
    private let lock = NSLock()
    private static let maxEntries = 1 << 20

    public subscript(cp: UInt32) -> String {
        lock.lock(); defer { lock.unlock() }
        let i = Int(cp & ~Cell.clusterBit)
        return i < strings.count ? strings[i] : "\u{FFFD}"
    }
    func intern(_ s: String) -> UInt32? {
        lock.lock(); defer { lock.unlock() }
        // La clave usa los escalares exactos: Swift iguala cadenas canónicamente equivalentes,
        // lo que aquí solo unifica formas que se dibujan igual.
        if let i = index[s] { return i | Cell.clusterBit }
        guard strings.count < Self.maxEntries else { return nil }
        let i = UInt32(strings.count)
        strings.append(s); index[s] = i
        return i | Cell.clusterBit
    }
}

public struct Line {
    public var cells: [Cell]
    /// La línea continúa en la siguiente (salto automático, no un LF).
    public var wrapped = false

    init(cols: Int, fill: Cell = Cell()) { cells = [Cell](repeating: fill, count: cols) }
    init(cells: [Cell], wrapped: Bool) { self.cells = cells; self.wrapped = wrapped }

    var contentCount: Int {
        var n = cells.count
        while n > 0, cells[n - 1].isBlank { n -= 1 }
        return n
    }
    mutating func pad(to cols: Int) {
        if cells.count < cols { cells.append(contentsOf: repeatElement(Cell(), count: cols - cells.count)) }
    }
}

/// Historial con límite: búfer circular.
struct Scrollback {
    private var storage: [Line] = []
    private var head = 0
    let limit: Int
    /// Líneas descartadas desde el inicio; da números de línea absolutos estables.
    private(set) var dropped = 0

    init(limit: Int, dropped: Int = 0) { self.limit = max(0, limit); self.dropped = dropped }
    var count: Int { storage.count }

    mutating func append(_ line: Line) {
        guard limit > 0 else { dropped += 1; return }
        if storage.count < limit { storage.append(line); return }
        storage[head] = line
        head += 1
        if head == limit { head = 0 }
        dropped += 1
    }
    subscript(i: Int) -> Line {
        let j = head + i
        return storage[j >= storage.count ? j - storage.count : j]
    }
    mutating func clear() {
        dropped += storage.count
        storage.removeAll(); head = 0
    }
}

enum CharWidth {
    /// Anchura de todos los escalares (0, 1, 2), expandida una vez.
    static let table: UnsafeMutablePointer<UInt8> = {
        let p = UnsafeMutablePointer<UInt8>.allocate(capacity: 0x110000)
        p.initialize(repeating: 1, count: 0x110000)
        for (ranges, w) in [(wideRanges, UInt8(2)), (zeroWidthRanges, UInt8(0))] {
            for i in stride(from: 0, to: ranges.count, by: 2) {
                for c in ranges[i]...ranges[i + 1] { p[Int(c)] = w }
            }
        }
        return p
    }()
}
