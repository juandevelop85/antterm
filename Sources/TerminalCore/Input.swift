import Foundation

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
}

public enum KeyAction: Int { case press = 1, repeated = 2, release = 3 }

public struct KeyInput {
    public var key: Key, mods: KeyMods, text: String, shifted: UInt32?, action: KeyAction
    public init(_ key: Key, _ mods: KeyMods = [], text: String = "", shifted: UInt32? = nil, action: KeyAction = .press) {
        self.key = key; self.mods = mods; self.text = text; self.shifted = shifted; self.action = action
    }
}

private let ESC = "\u{1b}"

extension Terminal {
    public func encode(_ k: KeyInput) -> [UInt8] {
        let s = kittyFlags == 0 ? (k.action == .release ? "" : legacy(k)) : kitty(k)
        return Array(s.utf8)
    }

    /// Letra final o número `~` de una tecla de función.
    private func function(_ key: Key) -> (num: Int, final: String)? {
        switch key {
        case .up: return (1, "A")
        case .down: return (1, "B")
        case .right: return (1, "C")
        case .left: return (1, "D")
        case .home: return (1, "H")
        case .end: return (1, "F")
        case .insert: return (2, "~")
        case .delete: return (3, "~")
        case .pageUp: return (5, "~")
        case .pageDown: return (6, "~")
        case .f(let n) where (1...4).contains(n): return (1, ["P", "Q", "R", "S"][n - 1])
        case .f(let n) where (5...20).contains(n):
            return ([15, 17, 18, 19, 20, 21, 23, 24, 25, 26, 28, 29, 31, 32, 33, 34][n - 5], "~")
        default: return nil
        }
    }

    private func legacy(_ k: KeyInput) -> String {
        let alt = k.mods.contains(.alt) ? ESC : "", m = 1 + (k.mods.rawValue & 7)
        if let f = function(k.key) {
            if m > 1 { return "\(ESC)[\(f.num);\(m)\(f.final)" }
            if f.final == "~" { return "\(ESC)[\(f.num)~" }
            if case .f = k.key { return "\(ESC)O\(f.final)" }
            return ESC + (modes.appCursor ? "O" : "[") + f.final
        }
        switch k.key {
        case .enter: return alt + "\r"
        case .tab: return k.mods.contains(.shift) ? "\(ESC)[Z" : alt + "\t"
        case .backspace: return alt + (k.mods.contains(.ctrl) ? "\u{08}" : "\u{7f}")
        case .escape: return alt + ESC
        case .char(let base):
            if k.mods.contains(.cmd) { return "" }
            if k.mods.contains(.ctrl), let c = Self.control(k.shifted ?? base) ?? Self.control(base) { return alt + c }
            return k.text.isEmpty ? "" : alt + k.text
        default: return ""
        }
    }

    static func control(_ cp: UInt32) -> String? {
        let v: UInt32
        switch cp {
        case 0x61...0x7A: v = cp - 0x60
        case 0x40...0x5F: v = cp - 0x40
        case 0x20, 0x32: v = 0
        case 0x33...0x37: v = cp - 0x33 + 0x1B
        case 0x38, 0x3F: v = 0x7F
        case 0x2F, 0x2D: v = 0x1F
        default: return nil
        }
        return Unicode.Scalar(v).map { String($0) }
    }

    /// https://sw.kovidgoyal.net/kitty/keyboard-protocol/
    private func kitty(_ k: KeyInput) -> String {
        let flags = kittyFlags
        let events = flags & 2 != 0, all = flags & 8 != 0
        if k.action == .release && !events { return "" }
        let m = 1 + (k.mods.rawValue & 15)
        let event = events && k.action != .press ? ":\(k.action.rawValue)" : ""
        let modField = m > 1 || !event.isEmpty ? ";\(m)\(event)" : ""

        if let f = function(k.key) {
            if k.key == .f(3) { return "\(ESC)[13\(modField)~" }
            if f.final == "~" { return "\(ESC)[\(f.num)\(modField)~" }
            return modField.isEmpty ? "\(ESC)[\(f.final)" : "\(ESC)[1\(modField)\(f.final)"
        }
        let code: UInt32
        switch k.key {
        case .escape: code = 27
        case .enter, .tab, .backspace:
            code = k.key == .enter ? 13 : k.key == .tab ? 9 : 127
            if !all && m == 1 { return k.action == .release ? "" : k.key == .enter ? "\r" : k.key == .tab ? "\t" : "\u{7f}" }
        case .char(let base):
            code = base
            let plain = k.mods.isSubset(of: [.shift])
            if !all && plain { return k.action == .release ? "" : k.text }
        default: return ""
        }
        var out = "\(ESC)[\(code)"
        if flags & 4 != 0, k.mods.contains(.shift), let s = k.shifted, s != code { out += ":\(s)" }
        if all, flags & 16 != 0, k.action != .release, !k.text.isEmpty, k.text.unicodeScalars.allSatisfy({ $0.value >= 0x20 && $0.value != 0x7F }) {
            let cps = k.text.unicodeScalars.map { String($0.value) }.joined(separator: ":")
            return out + (modField.isEmpty ? ";" : modField) + ";\(cps)u"
        }
        return out + modField + "u"
    }

    // MARK: Ratón

    public enum MouseKind { case press, release, motion }

    /// button: 0 izq., 1 central, 2 der., 3 ninguno, 64/65 rueda. Coordenadas base 0.
    public func encodeMouse(_ kind: MouseKind, button: Int, mods: KeyMods, x: Int, y: Int, px: Int = 0, py: Int = 0) -> [UInt8] {
        switch modes.mouse {
        case .off: return []
        case .x10: if kind != .press || button > 2 { return [] }
        case .normal: if kind == .motion { return [] }
        case .button: if kind == .motion && button == 3 { return [] }
        case .any: break
        }
        var b = button
        if modes.mouse != .x10 {
            if mods.contains(.shift) { b += 4 }
            if mods.contains(.alt) { b += 8 }
            if mods.contains(.ctrl) { b += 16 }
        }
        if kind == .motion { b += 32 }
        let cx = min(max(x, 0), cols - 1) + 1, cy = min(max(y, 0), rows - 1) + 1
        switch modes.mouseFormat {
        case .sgr: return Array("\(ESC)[<\(b);\(cx);\(cy)\(kind == .release ? "m" : "M")".utf8)
        case .sgrPixels: return Array("\(ESC)[<\(b);\(max(px, 0) + 1);\(max(py, 0) + 1)\(kind == .release ? "m" : "M")".utf8)
        default: break
        }
        if kind == .release { b = b & ~3 | 3 }
        switch modes.mouseFormat {
        case .urxvt: return Array("\(ESC)[\(b + 32);\(cx);\(cy)M".utf8)
        case .utf8:
            var s = "\(ESC)[M"
            for v in [b + 32, cx + 32, cy + 32] { s.unicodeScalars.append(Unicode.Scalar(UInt32(min(v, 2047)))!) }
            return Array(s.utf8)
        default:
            guard cx <= 223, cy <= 223 else { return [] }
            return [0x1B, 0x5B, 0x4D, UInt8(b + 32), UInt8(cx + 32), UInt8(cy + 32)]
        }
    }

    /// Prepara texto pegado. Quita controles que podrían escapar del pegado delimitado.
    public func encodePaste(_ text: String) -> [UInt8] {
        let normalized = text.replacingOccurrences(of: "\r\n", with: "\n").replacingOccurrences(of: "\r", with: "\n")
        let safe = String(String.UnicodeScalarView(normalized.unicodeScalars.filter {
            $0.value >= 0x20 && $0.value != 0x7F && !(0x80...0x9F).contains($0.value) || $0 == "\n" || $0 == "\t"
        }))
        if modes.bracketedPaste { return Array("\(ESC)[200~\(safe)\(ESC)[201~".utf8) }
        return Array(safe.replacingOccurrences(of: "\n", with: "\r").utf8)
    }
}
