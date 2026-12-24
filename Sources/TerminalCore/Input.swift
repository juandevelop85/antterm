import AntBridge

public struct KeyMods: OptionSet {
    public let rawValue: Int
    public init(rawValue: Int) { self.rawValue = rawValue }
    public static let shift = KeyMods(rawValue: 1), alt = KeyMods(rawValue: 2)
    public static let ctrl = KeyMods(rawValue: 4), cmd = KeyMods(rawValue: 8)
}

public enum Key: Equatable {
    case enter, tab, backspace, escape, up, down, left, right, home, end, pageUp, pageDown, insert, delete
    case f(Int)
    /// Tecla de texto: escalar sin modificadores.
    case char(UInt32)

    private static let named: [Key] = [.enter, .tab, .backspace, .escape, .up, .down, .left, .right, .home, .end, .pageUp, .pageDown, .insert, .delete]
    var c: (kind: UInt8, value: UInt32) {
        switch self {
        case .f(let n): return (14, UInt32(n))
        case .char(let v): return (15, v)
        default: return (UInt8(Self.named.firstIndex(of: self)!), 0)
        }
    }
}

public enum KeyAction: Int { case press = 1, repeated = 2, release = 3 }

public struct KeyInput {
    public var key: Key, mods: KeyMods, text: String, shifted: UInt32?, action: KeyAction
    public init(_ key: Key, _ mods: KeyMods = [], text: String = "", shifted: UInt32? = nil, action: KeyAction = .press) {
        self.key = key; self.mods = mods; self.text = text; self.shifted = shifted; self.action = action
    }
}

extension Terminal {
    public func encode(_ k: KeyInput) -> [UInt8] {
        let (kind, value) = k.key.c
        var c = AntKey(kind: kind, mods: UInt8(k.mods.rawValue), action: UInt8(k.action.rawValue), value: value, shifted: k.shifted ?? 0)
        return k.text.lend { bytes(ant_term_encode(ptr, &c, $0, $1))! }
    }

    public enum MouseKind: UInt8 { case press, release, motion }

    /// Botones: 0 izq., 1 central, 2 der., 3 ninguno, 64/65 rueda. Coordenadas desde 0.
    public func encodeMouse(_ kind: MouseKind, button: Int, mods: KeyMods, x: Int, y: Int, px: Int = 0, py: Int = 0) -> [UInt8] {
        bytes(ant_term_encode_mouse(ptr, kind.rawValue, UInt32(button), UInt8(mods.rawValue), Int64(x), Int64(y), Int64(px), Int64(py)))!
    }
    public func encodePaste(_ text: String) -> [UInt8] { text.lend { bytes(ant_term_encode_paste(ptr, $0, $1))! } }
}
