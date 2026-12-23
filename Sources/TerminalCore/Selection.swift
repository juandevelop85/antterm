import Foundation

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
}

public struct SearchMatch: Equatable { public var start: GridPoint, end: GridPoint }

extension Terminal {
    private static let separators = Set<Character>(" \t\"'`()[]{}<>|│,;")

    /// Texto y columna de cada carácter de una línea lógica (uniendo saltos automáticos).
    func logicalLine(containing n: Int) -> (chars: [(Character, GridPoint)], first: Int, last: Int)? {
        guard line(abs: n) != nil else { return nil }
        var a = n, b = n
        while let l = line(abs: a - 1), l.wrapped, n - a < 1000 { a -= 1 }
        while let l = line(abs: b), l.wrapped, line(abs: b + 1) != nil, b - n < 1000 { b += 1 }
        var out: [(Character, GridPoint)] = []
        for y in a...b {
            guard let l = line(abs: y) else { continue }
            for (x, c) in l.cells.enumerated() where c.flags.isDisjoint(with: [.spacer, .spacerHead]) {
                out.append((c.text.first ?? " ", GridPoint(line: y, col: x)))
            }
        }
        return (out, a, b)
    }

    public func wordSelection(at p: GridPoint) -> Selection {
        guard let (chars, _, _) = logicalLine(containing: p.line),
              let i = chars.lastIndex(where: { $0.1 <= p }), chars[i].1.line == p.line else { return Selection(anchor: p, head: p) }
        let sep = Self.separators.contains(chars[i].0)
        var a = i, b = i
        while a > 0, Self.separators.contains(chars[a - 1].0) == sep, !sep || chars[a - 1].0 == chars[i].0 { a -= 1 }
        while b + 1 < chars.count, Self.separators.contains(chars[b + 1].0) == sep, !sep || chars[b + 1].0 == chars[i].0 { b += 1 }
        return Selection(anchor: chars[a].1, head: chars[b].1)
    }
    public func lineSelection(at p: GridPoint) -> Selection {
        guard let (_, a, b) = logicalLine(containing: p.line) else { return Selection(anchor: p, head: p) }
        return Selection(anchor: GridPoint(line: a, col: 0), head: GridPoint(line: b, col: cols - 1))
    }
    public func selectAll() {
        selection = Selection(anchor: GridPoint(line: firstAbsLine, col: 0),
                              head: GridPoint(line: firstAbsLine + totalLines - 1, col: cols - 1))
    }

    public func text(in sel: Selection) -> String {
        var out = ""
        for y in max(sel.start.line, firstAbsLine)...max(sel.end.line, firstAbsLine) {
            guard let l = line(abs: y), let range = sel.columns(line: y, cols: cols) else { continue }
            var row = ""
            for x in range where x < l.cells.count {
                let c = l.cells[x]
                if c.flags.isDisjoint(with: [.spacer, .spacerHead]) { row += c.text }
            }
            let joins = l.wrapped && !sel.rectangular
            if !joins { while row.last == " " { row.removeLast() } }
            out += row
            if y < sel.end.line && !joins { out += "\n" }
        }
        return out
    }
    public var selectedText: String? {
        guard let s = selection else { return nil }
        let t = text(in: s)
        return t.isEmpty ? nil : t
    }

    /// URL bajo un punto: OSC 8 o texto con esquema http/https/file/mailto.
    public func url(at p: GridPoint) -> String? {
        if let l = line(abs: p.line), p.col < l.cells.count, let u = link(at: l.cells[p.col].link) { return u }
        guard let (chars, _, _) = logicalLine(containing: p.line), let i = chars.firstIndex(where: { $0.1 == p }) else { return nil }
        let text = String(chars.map(\.0))
        guard let re = try? NSRegularExpression(pattern: #"(https?://|file://|mailto:)[^\s"'<>`│]+"#) else { return nil }
        for m in re.matches(in: text, range: NSRange(text.startIndex..., in: text)) {
            guard let r = Range(m.range, in: text) else { continue }
            var url = String(text[r])
            // Puntuación final que normalmente pertenece a la frase.
            while let c = url.last, ".,;:!?".contains(c) || (c == ")" && !url.contains("(")) || (c == "]" && !url.contains("[")) { url.removeLast() }
            let a = text.distance(from: text.startIndex, to: r.lowerBound)
            if i >= a && i < a + url.count { return url }
        }
        return nil
    }

    /// Búsqueda sin distinguir mayúsculas en todo el historial, de arriba abajo.
    public func search(_ query: String) -> [SearchMatch] {
        let q = Array(query.lowercased())
        guard !q.isEmpty else { return [] }
        var out: [SearchMatch] = []
        var n = firstAbsLine
        let end = firstAbsLine + totalLines
        while n < end {
            guard let (chars, _, last) = logicalLine(containing: n) else { break }
            let hay = chars.map { Character($0.0.lowercased().first.map(String.init) ?? " ") }
            var i = 0
            while i + q.count <= hay.count {
                if hay[i] == q[0], hay[i..<(i + q.count)].elementsEqual(q) {
                    out.append(SearchMatch(start: chars[i].1, end: chars[i + q.count - 1].1))
                    i += q.count
                } else { i += 1 }
            }
            n = last + 1
        }
        return out
    }
}
