import Foundation

/// Máquina de estados basada en el analizador VT500 de Paul Williams (vt100.net), con UTF-8.
enum ParserState {
    case ground, escape, escapeIntermediate
    case csiEntry, csiParam, csiIgnore
    case osc, dcsEntry, dcs, ignoreString
}

extension Terminal {
    static let maxString = 1 << 20

    public func feed(_ s: String) { var s = s; s.withUTF8 { feed($0) } }
    public func feed(_ bytes: [UInt8]) { bytes.withUnsafeBufferPointer { feed($0) } }

    public func feed(_ buf: UnsafeBufferPointer<UInt8>) {
        guard let p = buf.baseAddress else { return }
        let n = buf.count
        var i = 0
        while i < n {
            if state == .ground {
                if utf8Need == 0 {
                    var j = i
                    while j < n, p[j] &- 0x20 < 0x5F { j += 1 }
                    if j > i { printASCII(p + i, j - i); i = j; continue }
                }
                ground(p[i])
            } else { step(p[i]) }
            i += 1
        }
    }

    private func ground(_ b: UInt8) {
        if utf8Need > 0 {
            if b >= utf8Low && b <= utf8High {
                utf8Acc = utf8Acc << 6 | UInt32(b & 0x3F)
                utf8Low = 0x80; utf8High = 0xBF
                utf8Need -= 1
                if utf8Need == 0 { printScalar(utf8Acc) }
                return
            }
            // Secuencia truncada: un U+FFFD y se reinterpreta el byte.
            utf8Need = 0; utf8Low = 0x80; utf8High = 0xBF
            printScalar(0xFFFD)
            if b >= 0x20 && b < 0x7F { printScalar(UInt32(b)); return }
        }
        switch b {
        case 0x1B: beginEscape()
        case 0..<0x20: execute(b)
        case 0x7F: break
        case 0xC2...0xDF: utf8Need = 1; utf8Acc = UInt32(b & 0x1F)
        case 0xE0...0xEF:
            utf8Need = 2; utf8Acc = UInt32(b & 0x0F)
            if b == 0xE0 { utf8Low = 0xA0 } else if b == 0xED { utf8High = 0x9F }
        case 0xF0...0xF4:
            utf8Need = 3; utf8Acc = UInt32(b & 0x07)
            if b == 0xF0 { utf8Low = 0x90 } else if b == 0xF4 { utf8High = 0x8F }
        default: printScalar(0xFFFD)
        }
    }

    private func beginEscape() { state = .escape; intermediate = 0; prefix = 0 }

    private func step(_ b: UInt8) {
        // CAN, SUB y ESC funcionan desde cualquier estado.
        if b == 0x18 || b == 0x1A { state = .ground; return }
        if b == 0x1B {
            if state == .osc { dispatchOSC(terminator: "\u{1b}\\") } else if state == .dcs { dispatchDCS() }
            beginEscape(); return
        }
        switch state {
        case .ground: ground(b)
        case .escape, .escapeIntermediate:
            if b < 0x20 { execute(b); return }
            if b < 0x30 { intermediate = b; state = .escapeIntermediate; return }
            if b == 0x7F { return }
            let first = state == .escape
            state = .ground
            if first {
                switch b {
                case 0x5B: state = .csiEntry; paramCount = 0; paramIsSub = 0; prefix = 0; intermediate = 0; return
                case 0x5D: state = .osc; stringBuffer.removeAll(keepingCapacity: true); stringOverflow = false; return
                case 0x50: state = .dcs; stringBuffer.removeAll(keepingCapacity: true); stringOverflow = false; return
                case 0x58, 0x5E, 0x5F: state = .ignoreString; return
                default: break
                }
            }
            dispatchESC(b)
        case .csiEntry, .csiParam:
            switch b {
            case 0..<0x20: execute(b)
            case 0x30...0x39:
                if paramCount == 0 { paramCount = 1; params[0] = -1 }
                let i = paramCount - 1
                params[i] = min(max(params[i], 0) * 10 + Int(b - 0x30), 65535)
                state = .csiParam
            case 0x3A, 0x3B:
                if paramCount == 0 { paramCount = 1; params[0] = -1 }
                guard paramCount < 32 else { state = .csiIgnore; return }
                if b == 0x3A { paramIsSub |= 1 << UInt32(paramCount) }
                params[paramCount] = -1
                paramCount += 1
                state = .csiParam
            case 0x3C...0x3F:
                if state == .csiEntry { prefix = b; state = .csiParam } else { state = .csiIgnore }
            case 0x20...0x2F: intermediate = b
            case 0x40...0x7E: state = .ground; dispatchCSI(b)
            default: break
            }
        case .csiIgnore:
            if b < 0x20 { execute(b) } else if b >= 0x40 && b <= 0x7E { state = .ground }
        case .osc:
            if b == 0x07 { state = .ground; dispatchOSC(terminator: "\u{07}"); return }
            if b >= 0x20 { collect(b) }
        case .dcs: collect(b)
        case .dcsEntry, .ignoreString: break
        }
    }
    private func collect(_ b: UInt8) {
        if stringBuffer.count < Self.maxString { stringBuffer.append(b) } else { stringOverflow = true }
    }

    private func execute(_ b: UInt8) {
        switch b {
        case 0x07: emit(.bell)
        case 0x08: backspace()
        case 0x09: tab()
        case 0x0A, 0x0B, 0x0C: lineFeed()
        case 0x0D: carriageReturn()
        case 0x0E: shiftOut = true
        case 0x0F: shiftOut = false
        default: break
        }
    }

    private func dispatchESC(_ b: UInt8) {
        switch (intermediate, b) {
        case (0x28, _): g0Special = b == 0x30
        case (0x29, _): g1Special = b == 0x30
        case (0x23, 0x38): // DECALN
            top = 0; bottom = rows - 1; left = 0; right = cols - 1
            for y in 0..<rows {
                lines[y].wrapped = false
                for x in 0..<cols { var c = Cell(); c.cp = 0x45; lines[y].cells[x] = c }
            }
            cur = Cursor()
        case (0, 0x37): saveCursor()
        case (0, 0x38): restoreCursor()
        case (0, 0x44): cur.pendingWrap = false; index()
        case (0, 0x45): cur.pendingWrap = false; cur.x = left; index()
        case (0, 0x48): tabs[cur.x] = true
        case (0, 0x4D): cur.pendingWrap = false; reverseIndex()
        case (0, 0x63): fullReset()
        case (0, 0x3D): modes.appKeypad = true
        case (0, 0x3E): modes.appKeypad = false
        default: break
        }
    }

    /// Parámetro donde 0 u omitido significan 1.
    private func p1(_ i: Int) -> Int { i < paramCount && params[i] > 0 ? params[i] : 1 }
    private func p0(_ i: Int) -> Int { i < paramCount && params[i] > 0 ? params[i] : 0 }

    private func dispatchCSI(_ b: UInt8) {
        let ch = Character(Unicode.Scalar(b))
        if intermediate != 0 {
            switch (prefix, intermediate, ch) {
            case (0, 0x20, "q"):
                let v = p0(0)
                guard v <= 6 else { return }
                if v == 0 { cursorShape = defaultCursorShape; cursorBlink = defaultCursorBlink; return }
                cursorShape = v <= 2 ? .block : v <= 4 ? .underline : .bar
                cursorBlink = v % 2 == 1
            case (0, 0x21, "p"): softReset()
            case (_, 0x24, "p"): reportMode(p0(0), dec: prefix == 0x3F)
            default: break
            }
            return
        }
        switch prefix {
        case 0: break
        case 0x3F: // ?
            switch ch {
            case "h": for i in 0..<paramCount { setDEC(params[i], true) }
            case "l": for i in 0..<paramCount { setDEC(params[i], false) }
            case "J": eraseDisplay(p0(0))
            case "K": eraseLine(p0(0))
            case "u": respond("\u{1b}[?\(kittyFlags)u")
            case "n":
                if p0(0) == 6 { reportCursor(dec: true) }
                if p0(0) == 996 { reportColorScheme() }
            default: break
            }
            return
        case 0x3E: // >
            switch ch {
            case "c": respond("\u{1b}[>1;10;0c")
            case "q": respond("\u{1b}P>|antTerm \(antVersion)\u{1b}\\")
            case "u":
                if kittyStack.count >= 32 { kittyStack.removeFirst() }
                kittyStack.append(p0(0) & 31)
            default: break
            }
            return
        case 0x3C: // <
            if ch == "u" {
                for _ in 0..<min(p1(0), kittyStack.count) { kittyStack.removeLast() }
                if kittyStack.isEmpty { kittyStack = [0] }
            }
            return
        case 0x3D: // =
            if ch == "u" {
                let f = p0(0) & 31, i = kittyStack.count - 1
                switch p1(1) {
                case 1: kittyStack[i] = f
                case 2: kittyStack[i] |= f
                case 3: kittyStack[i] &= ~f
                default: break
                }
            }
            return
        default: return
        }
        switch ch {
        case "@": insertCells(p1(0))
        case "A", "k": moveBy(dy: -p1(0))
        case "B", "e": moveBy(dy: p1(0))
        case "C", "a": moveBy(dx: p1(0))
        case "D", "j": moveBy(dx: -p1(0))
        case "E": moveBy(dy: p1(0)); carriageReturn()
        case "F": moveBy(dy: -p1(0)); carriageReturn()
        case "G", "`": moveTo(x: p1(0) - 1)
        case "H", "f": moveTo(x: p1(1) - 1, y: p1(0) - 1)
        case "I": tab(p1(0))
        case "J": eraseDisplay(p0(0))
        case "K": eraseLine(p0(0))
        case "L": insertLines(p1(0))
        case "M": deleteLines(p1(0))
        case "P": deleteCells(p1(0))
        case "S": cur.pendingWrap = false; scrollUp(p1(0))
        case "T": if paramCount <= 1 { cur.pendingWrap = false; scrollDown(p1(0), from: top) }
        case "X": eraseChars(p1(0))
        case "Z": backTab(p1(0))
        case "b": if lastPrinted != 0 { for _ in 0..<min(p1(0), cols * rows) { printScalar(lastPrinted) } }
        case "c": if p0(0) == 0 { respond("\u{1b}[?62;22;52c") }
        case "d": moveTo(y: p1(0) - 1)
        case "g": if p0(0) == 0 { tabs[cur.x] = false } else if p0(0) == 3 { tabs = tabs.map { _ in false } }
        case "h", "l":
            for i in 0..<paramCount {
                if params[i] == 4 { modes.insert = ch == "h" }
                if params[i] == 20 { modes.newline = ch == "h" }
            }
        case "m": sgr()
        case "n":
            if p0(0) == 5 { respond("\u{1b}[0n") }
            if p0(0) == 6 { reportCursor(dec: false) }
        case "r":
            let t = p1(0) - 1, bt = p0(1) == 0 ? rows - 1 : min(p0(1), rows) - 1
            if t < bt { top = t; bottom = bt; moveTo(x: 0, y: 0) }
        case "s":
            if modes.lrMargins {
                let l = p1(0) - 1, r = p0(1) == 0 ? cols - 1 : min(p0(1), cols) - 1
                if l < r { left = l; right = r; moveTo(x: 0, y: 0) }
            } else { saveCursor() }
        case "u": restoreCursor()
        case "t": windowOp()
        default: break
        }
    }

    private func reportCursor(dec: Bool) {
        let y = cur.y - (modes.origin ? top : 0) + 1, x = cur.x - (modes.origin ? left : 0) + 1
        respond("\u{1b}[\(dec ? "?" : "")\(y);\(x)R")
    }
    public func reportColorScheme() {
        respond("\u{1b}[?997;\(luminance(colors.background) > 0.5 ? 2 : 1)n")
    }
    private func windowOp() {
        switch p0(0) {
        case 14: respond("\u{1b}[4;\(rows * cellPixelSize.h);\(cols * cellPixelSize.w)t")
        case 16: respond("\u{1b}[6;\(cellPixelSize.h);\(cellPixelSize.w)t")
        case 18: respond("\u{1b}[8;\(rows);\(cols)t")
        case 22: if titleStack.count < 32 { titleStack.append(title) }
        case 23: if let t = titleStack.popLast() { title = t; emit(.title(t)) }
        default: break
        }
    }

    // MARK: SGR

    private func isSub(_ i: Int) -> Bool { i < paramCount && paramIsSub & (1 << UInt32(i)) != 0 }

    private func sgr() {
        if paramCount == 0 { resetPen(); return }
        var i = 0
        while i < paramCount {
            let v = max(params[i], 0)
            var next = i + 1
            while isSub(next) { next += 1 } // subparámetros de este atributo
            switch v {
            case 0: resetPen()
            case 1: pen.flags.insert(.bold)
            case 2: pen.flags.insert(.faint)
            case 3: pen.flags.insert(.italic)
            case 4: pen.flags = pen.flags.withUnderline(next > i + 1 ? min(max(params[i + 1], 0), 5) : 1)
            case 5, 6: pen.flags.insert(.blink)
            case 7: pen.flags.insert(.inverse)
            case 8: pen.flags.insert(.invisible)
            case 9: pen.flags.insert(.strike)
            case 21: pen.flags = pen.flags.withUnderline(2)
            case 22: pen.flags.subtract([.bold, .faint])
            case 23: pen.flags.remove(.italic)
            case 24: pen.flags = pen.flags.withUnderline(0)
            case 25: pen.flags.remove(.blink)
            case 27: pen.flags.remove(.inverse)
            case 28: pen.flags.remove(.invisible)
            case 29: pen.flags.remove(.strike)
            case 30...37: pen.fg = PackedColor.indexed(v - 30)
            case 39: pen.fg = 0
            case 40...47: pen.bg = PackedColor.indexed(v - 40)
            case 49: pen.bg = 0
            case 53: pen.flags.insert(.overline)
            case 55: pen.flags.remove(.overline)
            case 59: pen.ul = 0
            case 90...97: pen.fg = PackedColor.indexed(v - 90 + 8)
            case 100...107: pen.bg = PackedColor.indexed(v - 100 + 8)
            case 38, 48, 58:
                var color: UInt32?
                if next > i + 1 { color = subColor(i + 1, next) } else {
                    // Forma con punto y coma: 38;5;n o 38;2;r;g;b
                    let kind = p0(i + 1)
                    if kind == 5, i + 2 < paramCount { color = PackedColor.indexed(p0(i + 2)); next = i + 3 }
                    else if kind == 2, i + 4 < paramCount { color = PackedColor.rgb(p0(i + 2), p0(i + 3), p0(i + 4)); next = i + 5 }
                    else { next = paramCount }
                }
                if let color {
                    if v == 38 { pen.fg = color } else if v == 48 { pen.bg = color } else { pen.ul = color }
                }
            default: break
            }
            i = next
        }
    }
    private func subColor(_ a: Int, _ end: Int) -> UInt32? {
        let n = end - a
        if p0(a) == 5, n >= 2 { return PackedColor.indexed(p0(a + 1)) }
        // 2:r:g:b o 2:espacio:r:g:b
        if p0(a) == 2, n >= 4 { let o = n >= 5 ? a + 2 : a + 1; return PackedColor.rgb(p0(o), p0(o + 1), p0(o + 2)) }
        return nil
    }
    private func resetPen() { let l = pen.link; pen = Cell(); pen.link = l }

    // MARK: Modos

    private func setDEC(_ m: Int, _ on: Bool) {
        switch m {
        case 1: modes.appCursor = on
        case 5: modes.reverseVideo = on
        case 6: modes.origin = on; moveTo(x: 0, y: 0)
        case 7: modes.autowrap = on
        case 9, 1000, 1002, 1003:
            if on { modes.mouse = MouseMode(rawValue: m)! } else { modes.mouse = .off }
        case 12: cursorBlink = on
        case 25: modes.cursorVisible = on
        case 45: modes.reverseWrap = on
        case 47: switchScreen(alt: on, clear: false)
        case 66: modes.appKeypad = on
        case 69: modes.lrMargins = on; if !on { left = 0; right = cols - 1 }
        case 1004: modes.focusEvents = on
        case 1005: modes.mouseFormat = on ? .utf8 : .legacy
        case 1006: modes.mouseFormat = on ? .sgr : .legacy
        case 1007: modes.altScroll = on
        case 1015: modes.mouseFormat = on ? .urxvt : .legacy
        case 1016: modes.mouseFormat = on ? .sgrPixels : .legacy
        case 1047:
            if !on && isAlt { switchScreen(alt: true, clear: true) }
            switchScreen(alt: on, clear: false)
        case 1048: if on { saveCursor() } else { restoreCursor() }
        case 1049:
            if on {
                if !isAlt { saveCursor() }
                switchScreen(alt: true, clear: true)
            } else if isAlt { switchScreen(alt: false, clear: false); restoreCursor() }
        case 2004: modes.bracketedPaste = on
        case 2026: setSync(on)
        case 2031: modes.colorSchemeReports = on
        case 2048: modes.inBandResize = on; if on { reportSize() }
        default: break
        }
    }

    private func reportMode(_ m: Int, dec: Bool) {
        var v: Bool?
        if dec {
            switch m {
            case 1: v = modes.appCursor
            case 5: v = modes.reverseVideo
            case 6: v = modes.origin
            case 7: v = modes.autowrap
            case 9: v = modes.mouse == .x10
            case 12: v = cursorBlink
            case 25: v = modes.cursorVisible
            case 45: v = modes.reverseWrap
            case 47, 1047, 1049: v = isAlt
            case 66: v = modes.appKeypad
            case 69: v = modes.lrMargins
            case 1000: v = modes.mouse == .normal
            case 1002: v = modes.mouse == .button
            case 1003: v = modes.mouse == .any
            case 1004: v = modes.focusEvents
            case 1005: v = modes.mouseFormat == .utf8
            case 1006: v = modes.mouseFormat == .sgr
            case 1007: v = modes.altScroll
            case 1015: v = modes.mouseFormat == .urxvt
            case 1016: v = modes.mouseFormat == .sgrPixels
            case 2004: v = modes.bracketedPaste
            case 2026: v = modes.syncOutput
            case 2031: v = modes.colorSchemeReports
            case 2048: v = modes.inBandResize
            default: break
            }
        } else if m == 4 { v = modes.insert } else if m == 20 { v = modes.newline }
        respond("\u{1b}[\(dec ? "?" : "")\(m);\(v.map { $0 ? 1 : 2 } ?? 0)$y")
    }

    // MARK: OSC y DCS

    private func dispatchOSC(terminator: String) {
        guard !stringOverflow else { return }
        let s = String(decoding: stringBuffer, as: UTF8.self)
        let cut = s.firstIndex(of: ";")
        guard let code = Int(s[..<(cut ?? s.endIndex)]) else { return }
        let arg = cut.map { String(s[s.index(after: $0)...]) } ?? ""
        switch code {
        case 0, 2:
            title = String(arg.prefix(1024)); emit(.title(title))
        case 4:
            let parts = arg.components(separatedBy: ";")
            for i in stride(from: 0, to: parts.count - 1, by: 2) {
                guard let n = Int(parts[i]), (0..<256).contains(n) else { continue }
                if parts[i + 1] == "?" { respond("\u{1b}]4;\(n);\(xcolor(colors.palette[n]))\(terminator)") }
                else if let c = parseColor(parts[i + 1]) { colors.palette[n] = c }
            }
        case 7: if let u = URL(string: arg), u.isFileURL { emit(.workingDirectory(u.path)) }
        case 8:
            // OSC 8 ; params ; URI
            guard let c = arg.firstIndex(of: ";") else { return }
            let uri = String(arg[arg.index(after: c)...])
            if uri.isEmpty { pen.link = 0 } else if let id = linkIndex[uri] { pen.link = id } else if links.count < 65535 {
                links.append(uri); linkIndex[uri] = UInt16(links.count - 1); pen.link = UInt16(links.count - 1)
            }
        case 10, 11, 12:
            for (k, v) in arg.components(separatedBy: ";").enumerated() where code + k <= 12 {
                let which = code + k
                if v == "?" {
                    let c = which == 10 ? colors.foreground : which == 11 ? colors.background : colors.cursor ?? colors.foreground
                    respond("\u{1b}]\(which);\(xcolor(c))\(terminator)")
                } else if let c = parseColor(v) {
                    if which == 10 { colors.foreground = c } else if which == 11 { colors.background = c } else { colors.cursor = c }
                    emit(.colorsChanged)
                }
            }
        case 52:
            // Solo escritura: leer el portapapeles desde un programa se rechaza a propósito.
            guard let c = arg.firstIndex(of: ";") else { return }
            let data = String(arg[arg.index(after: c)...])
            if data != "?", let d = Data(base64Encoded: data) { emit(.clipboard(String(decoding: d, as: UTF8.self))) }
        case 104:
            if arg.isEmpty { colors.palette = baseColors.palette }
            for n in arg.components(separatedBy: ";").compactMap({ Int($0) }) where (0..<256).contains(n) {
                colors.palette[n] = baseColors.palette[n]
            }
        case 110: colors.foreground = baseColors.foreground; emit(.colorsChanged)
        case 111: colors.background = baseColors.background; emit(.colorsChanged)
        case 112: colors.cursor = baseColors.cursor; emit(.colorsChanged)
        default: break
        }
    }
    private func xcolor(_ c: UInt32) -> String {
        func h(_ v: UInt32) -> String { let s = String(format: "%02x", v & 0xFF); return s + s }
        return "rgb:\(h(c >> 16))/\(h(c >> 8))/\(h(c))"
    }

    private func dispatchDCS() {
        guard !stringOverflow else { return }
        let s = String(decoding: stringBuffer, as: UTF8.self)
        if s.hasPrefix("$q") { // DECRQSS
            switch s.dropFirst(2) {
            case "m": respond("\u{1b}P1$r\(penSGR())m\u{1b}\\")
            case "r": respond("\u{1b}P1$r\(top + 1);\(bottom + 1)r\u{1b}\\")
            case "s": respond("\u{1b}P1$r\(left + 1);\(right + 1)s\u{1b}\\")
            case " q":
                let base = cursorShape == .block ? 2 : cursorShape == .underline ? 4 : 6
                respond("\u{1b}P1$r\(cursorBlink ? base - 1 : base) q\u{1b}\\")
            default: respond("\u{1b}P0$r\u{1b}\\")
            }
        } else if s.hasPrefix("+q") { // XTGETTCAP
            for hex in s.dropFirst(2).split(separator: ";") {
                let known = ["544E": "xterm-256color", "436F": "256", "524742": "8/8/8"]
                if let v = known[hex.uppercased()] {
                    respond("\u{1b}P1+r\(hex)=\(v.utf8.map { String(format: "%02X", $0) }.joined())\u{1b}\\")
                } else { respond("\u{1b}P0+r\(hex)\u{1b}\\") }
            }
        }
    }
    private func penSGR() -> String {
        var out = ["0"]
        let f = pen.flags
        for (flag, n) in [(CellFlags.bold, "1"), (.faint, "2"), (.italic, "3"), (.blink, "5"), (.inverse, "7"),
                          (.invisible, "8"), (.strike, "9"), (.overline, "53")] where f.contains(flag) { out.append(n) }
        if f.underline == 1 { out.append("4") } else if f.underline > 1 { out.append("4:\(f.underline)") }
        func color(_ c: UInt32, _ base: Int) {
            if c >> 24 == 1 {
                let i = Int(c & 0xFF)
                if base == 58 || i > 15 { out.append("\(base):5:\(i)") } else { out.append("\(i < 8 ? base - 8 + i : base + 52 + i - 8)") }
            } else if c >> 24 == 2 { out.append("\(base):2::\(c >> 16 & 0xFF):\(c >> 8 & 0xFF):\(c & 0xFF)") }
        }
        color(pen.fg, 38); color(pen.bg, 48); color(pen.ul, 58)
        return out.joined(separator: ";")
    }
}

public let antVersion = "0.1.0"

public func luminance(_ c: UInt32) -> Double {
    (0.2126 * Double(c >> 16 & 0xFF) + 0.7152 * Double(c >> 8 & 0xFF) + 0.0722 * Double(c & 0xFF)) / 255
}

/// Acepta #rgb, #rrggbb, rrggbb y rgb:h/h/h (1 a 4 dígitos).
public func parseColor(_ text: String) -> UInt32? {
    var s = text.trimmingCharacters(in: .whitespaces)
    if s.hasPrefix("rgb:") {
        let parts = s.dropFirst(4).split(separator: "/", omittingEmptySubsequences: false)
        guard parts.count == 3 else { return nil }
        var out: UInt32 = 0
        for p in parts {
            guard (1...4).contains(p.count), let v = UInt32(p, radix: 16) else { return nil }
            out = out << 8 | v * 255 / ((1 << (4 * UInt32(p.count))) - 1)
        }
        return out
    }
    if s.hasPrefix("#") { s.removeFirst() }
    guard s.allSatisfy(\.isHexDigit), let v = UInt32(s, radix: 16) else { return nil }
    if s.count == 6 { return v }
    if s.count == 3 { return (v >> 8 & 15) * 0x110000 | (v >> 4 & 15) * 0x1100 | (v & 15) * 0x11 }
    return nil
}
