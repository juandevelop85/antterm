import Foundation
import Testing
@testable import TerminalCore

private let E = "\u{1b}"
private extension Terminal {
    /// Pantalla activa, celda a celda.
    var lines: [Line] { (0..<rows).map { line(abs: firstAbsLine + scrollbackCount + $0)! } }
    static func text(of l: Line) -> String {
        var s = l.cells.filter { $0.flags.isDisjoint(with: [.spacer, .spacerHead]) }.map(\.text).joined()
        while s.last == " " { s.removeLast() }
        return s
    }
}
private func term(_ c: Int = 10, _ r: Int = 4, _ s: String = "", scrollback: Int = 100) -> Terminal {
    let t = Terminal(cols: c, rows: r, scrollback: scrollback); t.feed(s); return t
}
private func reply(_ t: Terminal) -> String { String(decoding: t.takeResponses(), as: UTF8.self) }
private func rows(_ t: Terminal) -> [String] { (0..<t.rows).map(t.rowText) }
private func hist(_ t: Terminal) -> [String] {
    (0..<t.scrollbackCount).map { Terminal.text(of: t.line(abs: t.firstAbsLine + $0)!) }
}

@Suite struct PrintingTests {
    @Test func textAndDeferredWrap() {
        let t = term(5, 3, "hello")
        #expect(t.cursorX == 4 && t.cursorY == 0) // el salto es diferido
        t.feed("X")
        #expect(rows(t) == ["hello", "X", ""])
        #expect(t.lines[0].wrapped)
    }
    @Test func noAutowrapOverwritesLastColumn() { #expect(rows(term(5, 2, "\(E)[?7labcdefgh")) == ["abcdh", ""]) }
    @Test func utf8SplitAcrossReads() {
        let t = term()
        for b in Array("ñ€😀".utf8) { t.feed([b]) }
        #expect(t.rowText(0) == "ñ€😀" && t.cursorX == 4)
    }
    @Test func invalidUTF8() {
        let t = term()
        t.feed([0xC3, 0x41, 0xFF, 0xE2, 0x82, 0x42, 0xED, 0xA0, 0x80])
        #expect(t.rowText(0) == "\u{FFFD}A\u{FFFD}\u{FFFD}B\u{FFFD}\u{FFFD}\u{FFFD}")
    }
    @Test func escapeInterruptsUTF8() {
        let t = term(); t.feed([0xE2, 0x82]); t.feed("\(E)[1mZ")
        #expect(t.rowText(0) == "\u{FFFD}Z" && t.lines[0].cells[1].flags.contains(.bold))
    }
    @Test func wideWrapsWhole() {
        let t = term(5, 2, "abcd日")
        #expect(rows(t) == ["abcd", "日"])
        #expect(t.lines[0].cells[4].flags.contains(.spacerHead))
    }
    @Test func overwriteHalfOfWide() { #expect(term(6, 1, "日本\(E)[2GX").rowText(0) == " X本") }
    @Test(arguments: [("e\u{301}", 1), ("👨‍👩‍👧", 2), ("👍🏽", 2), ("🇪🇸", 2), ("❤️", 2), ("한", 2), ("\u{1112}\u{1161}\u{11AB}", 2)])
    func graphemes(_ s: String, _ w: Int) {
        let t = term(10, 1, s)
        #expect(t.cursorX == w && t.lines[0].cells[0].text == s)
    }
    @Test func twoFlags() { let t = term(10, 1, "🇪🇸🇫🇷"); #expect(t.cursorX == 4 && t.lines[0].cells[2].text == "🇫🇷") }
    @Test func decGraphics() { #expect(term(10, 1, "\(E)(0lqk\(E)(Bq").rowText(0) == "┌─┐q") }
    @Test func shiftInOut() { #expect(term(10, 1, "\(E))0\u{0e}x\u{0f}x").rowText(0) == "│x") }
    @Test func insertMode() { #expect(term(6, 1, "abc\r\(E)[4hXY").rowText(0) == "XYabc") }
    @Test func rep() { #expect(term(10, 1, "a\(E)[3b").rowText(0) == "aaaa") }
}

@Suite struct ControlTests {
    @Test func movement() {
        let t = term(10, 5, "\(E)[3;4H*\(E)[2A\(E)[3D^\(E)[99;99H$")
        #expect(rows(t) == [" ^", "", "   *", "", "         $"])
    }
    @Test func tabs() {
        #expect(term(20, 1, "a\tb").rowText(0) == "a       b")
        #expect(term(20, 1, "\(E)[3g\(E)[5G\(E)H\r\tx").rowText(0) == "    x")
        #expect(term(20, 1, "\(E)[18G\(E)[Zx").rowText(0) == "                x")
    }
    @Test func eraseAndEdit() {
        #expect(term(6, 1, "abcdef\(E)[3G\(E)[K").rowText(0) == "ab")
        #expect(term(6, 1, "abcdef\(E)[3G\(E)[1K").rowText(0) == "   def")
        #expect(term(6, 1, "abcdef\(E)[2G\(E)[2P").rowText(0) == "adef")
        #expect(term(6, 1, "abcdef\(E)[2G\(E)[2@").rowText(0) == "a  bcd")
        #expect(term(6, 1, "abcdef\(E)[2G\(E)[2X").rowText(0) == "a  def")
        #expect(rows(term(3, 3, "a\r\nb\r\nc\(E)[2;1H\(E)[J")) == ["a", "", ""])
        #expect(rows(term(3, 3, "a\r\nb\r\nc\(E)[2;1H\(E)[1J")) == ["", "", "c"])
    }
    @Test func eraseUsesBackground() {
        let t = term(4, 1, "\(E)[44m\(E)[2J")
        #expect(t.lines[0].cells[3].bg == PackedColor.indexed(4))
    }
    @Test func scrollRegion() {
        let t = term(5, 5, "1\r\n2\r\n3\r\n4\r\n5\(E)[2;4r\(E)[4;1H\n")
        #expect(rows(t) == ["1", "3", "4", "", "5"] && t.scrollbackCount == 0)
        t.feed("\(E)[2;1H\(E)M")
        #expect(rows(t) == ["1", "", "3", "4", "5"])
    }
    @Test func insertDeleteLines() {
        #expect(rows(term(5, 4, "1\r\n2\r\n3\r\n4\(E)[2;1H\(E)[L")) == ["1", "", "2", "3"])
        #expect(rows(term(5, 4, "1\r\n2\r\n3\r\n4\(E)[2;1H\(E)[2M")) == ["1", "4", "", ""])
    }
    @Test func leftRightMargins() {
        let t = term(6, 3, "abcdef\r\nghijkl\r\nmnopqr\(E)[?69h\(E)[2;4s\(E)[1;2H\(E)[M")
        #expect(rows(t) == ["ahijef", "gnopkl", "m   qr"])
        let u = term(6, 2, "\(E)[?69h\(E)[2;4s\(E)[1;2Hwxyz")
        #expect(rows(u) == [" wxy", " z"])
    }
    @Test func originMode() {
        let t = term(5, 5, "\(E)[2;4r\(E)[?6h\(E)[1;1HX\(E)[99;1HY")
        #expect(rows(t) == ["", "X", "", "Y", ""])
    }
    @Test func saveRestore() {
        let t = term(10, 3, "\(E)[2;3H\(E)[31m\(E)7\(E)[H\(E)[0m\(E)8A")
        #expect(t.rowText(1) == "  A" && t.lines[1].cells[2].fg == PackedColor.indexed(1))
    }
    @Test func altScreenRestores() {
        let t = term(10, 3, "shell$ \(E)[?1049h\(E)[HTUI")
        #expect(t.isAlt && t.rowText(0) == "TUI" && t.scrollbackCount == 0)
        t.feed("\n\n\n\n\n\(E)[?1049l!")
        #expect(!t.isAlt && rows(t) == ["shell$ !", "", ""])
    }
    @Test func malformedSequencesRecover() {
        let t = term(20, 2, "\(E)[1;2\u{18}a\(E)[?1?2hb\(E)[99999999999999Cc\(E)_apc\(E)\\d\(E)^x\(E)\\e")
        #expect(t.rowText(0).hasPrefix("ab"))
        t.feed("\(E)c\(E)[" + String(repeating: "1;", count: 500) + "mok")
        #expect(t.rowText(0) == "ok")
    }
    @Test func reset() {
        let t = term(10, 3, "\(E)[?1049h\(E)[31;1mxx\(E)[?1000h\(E)[>1u\(E)c")
        #expect(!t.isAlt && t.modes.mouse == .off && t.kittyFlags == 0 && t.screenText == "\n\n")
        t.feed("x"); var plain = Cell(); plain.cp = 0x78
        #expect(t.lines[0].cells[0] == plain) // tampoco queda estilo pendiente
    }
    /// Entrada aleatoria: no debe bloquearse ni romper invariantes.
    @Test func fuzz() {
        var rng = SystemRandomNumberGenerator()
        let pieces = ["\(E)[", "\(E)]", "\(E)P", "\(E)", ";", ":", "?", "1", "9", "200", "H", "m", "r", "s", "L", "M", "@", "P", "S", "T", "J", "K", "h", "l",
                      "69", "6", "1049", "日", "👍🏽", "🇪🇸", "\u{200D}", "\u{301}", "abc", "\n", "\r", "\u{8}", "\t", "\(E)M", "\(E)7", "\(E)8", "\(E)[?69h", "\(E)[2;5s", "\(E)[4h", "b", "X", "\u{FE0F}"]
        for _ in 0..<300 {
            let t = term(Int.random(in: 1...12, using: &rng), Int.random(in: 1...6, using: &rng), scrollback: 20)
            for _ in 0..<150 {
                if Int.random(in: 0..<20, using: &rng) == 0 {
                    t.resize(cols: Int.random(in: 1...14, using: &rng), rows: Int.random(in: 1...7, using: &rng))
                } else if Int.random(in: 0..<15, using: &rng) == 0 { t.feed([UInt8.random(in: 0...255, using: &rng)]) } else { t.feed(pieces.randomElement(using: &rng)!) }
                #expect((0..<t.cols).contains(t.cursorX) && (0..<t.rows).contains(t.cursorY))
                #expect(t.lines.count == t.rows && t.lines.allSatisfy { $0.cells.count == t.cols })
            }
        }
    }
}

@Suite struct ColorTests {
    private func pen(_ s: String) -> Cell { term(5, 1, "\(E)[\(s)mX").lines[0].cells[0] }
    @Test func sgr() {
        #expect(pen("31").fg == PackedColor.indexed(1) && pen("97").fg == PackedColor.indexed(15) && pen("102").bg == PackedColor.indexed(10))
        #expect(pen("38;5;200").fg == PackedColor.indexed(200))
        #expect(pen("38;2;1;2;3").fg == PackedColor.rgb(1, 2, 3))
        #expect(pen("38:2::1:2:3").fg == PackedColor.rgb(1, 2, 3) && pen("38:2:1:2:3").fg == PackedColor.rgb(1, 2, 3))
        #expect(pen("48;2;9;8;7;1").bg == PackedColor.rgb(9, 8, 7) && pen("48;2;9;8;7;1").flags.contains(.bold))
        #expect(pen("4:3;58:5:9").flags.underline == 3 && pen("4:3;58:5:9").ul == PackedColor.indexed(9))
        #expect(pen("4;31").flags.underline == 1 && pen("4:0").flags.underline == 0)
        #expect(pen("1;3;7;9;22").flags == [.italic, .inverse, .strike])
        #expect(pen("31;1;") .fg == 0)
    }
    @Test func queries() {
        let t = term(80, 24)
        t.baseColors.background = 0x102030
        t.feed("\(E)]11;?\u{07}"); #expect(reply(t) == "\(E)]11;rgb:1010/2020/3030\u{07}")
        t.feed("\(E)]4;1;#ff8000\(E)\\\(E)]4;1;?\(E)\\"); #expect(reply(t) == "\(E)]4;1;rgb:ffff/8080/0000\(E)\\")
        t.feed("\(E)]104;1\u{07}"); #expect(t.colors.palette[1] == t.baseColors.palette[1])
        t.feed("\(E)[5;7H\(E)[6n"); #expect(reply(t) == "\(E)[5;7R")
        t.feed("\(E)[c"); #expect(reply(t).hasPrefix("\(E)[?62"))
        t.feed("\(E)[?2026$p\(E)[?9999$p"); #expect(reply(t) == "\(E)[?2026;2$y\(E)[?9999;0$y")
        t.feed("\(E)[1;4:3;38;2;1;2;3m\(E)P$qm\(E)\\"); #expect(reply(t) == "\(E)P1$r0;1;4:3;38:2::1:2:3m\(E)\\")
        t.feed("\(E)[18t"); #expect(reply(t) == "\(E)[8;24;80t")
    }
    @Test func oscEvents() {
        let t = term(20, 2, "\(E)]0;título; con punto\u{07}\(E)]52;c;aG9sYQ==\u{07}\(E)]52;c;?\u{07}\(E)]8;;https://a.b\(E)\\hi\(E)]8;;\(E)\\!")
        #expect(t.takeEvents() == [.title("título; con punto"), .clipboard("hola")])
        #expect(reply(t) == "") // no se filtra el portapapeles
        #expect(t.url(at: GridPoint(line: 0, col: 1)) == "https://a.b" && t.url(at: GridPoint(line: 0, col: 2)) == nil)
    }
}

@Suite struct ScrollbackTests {
    @Test func limitAndStableLines() {
        let t = term(5, 2, (1...10).map { "\($0)" }.joined(separator: "\r\n"), scrollback: 4)
        #expect(hist(t) == ["5", "6", "7", "8"] && rows(t) == ["9", "10"])
        #expect(Terminal.text(of: t.line(abs: 8)!) == "9" && t.line(abs: 3) == nil)
    }
    @Test func viewStaysPut() {
        let t = term(5, 2, "1\r\n2\r\n3\r\n4")
        t.scrollView(by: 1); let top = t.viewTopAbs
        t.feed("\r\n5\r\n6")
        #expect(t.viewTopAbs == top && t.viewOffset == 3)
    }
    @Test func eraseScrollbackAndClear() {
        let t = term(5, 2, "1\r\n2\r\n3\r\n$ x"); t.feed("\(E)[3J")
        #expect(t.scrollbackCount == 0 && rows(t) == ["3", "$ x"])
        t.clearAll(); #expect(rows(t) == ["$ x", ""] && t.cursorY == 0)
    }
    @Test func reflowRoundTrip() {
        let t = term(10, 4, "abcdefghijKLMNO\r\n日本語テスト\r\n$ ")
        let before = rows(t)
        t.resize(cols: 5, rows: 4)
        #expect(hist(t) + rows(t) == ["abcde", "fghij", "KLMNO", "日本", "語テ", "スト", "$"])
        #expect(t.rowText(t.cursorY) == "$" && t.cursorX == 2)
        t.resize(cols: 10, rows: 4)
        #expect(hist(t) + rows(t) == ["abcdefghij", "KLMNO", "日本語テス", "ト", "$"].map { $0 } && before.last == "$")
    }
    @Test func heightChanges() {
        let t = term(5, 4, "1\r\n2\r\n3\r\n4")
        t.resize(cols: 5, rows: 2); #expect(rows(t) == ["3", "4"] && hist(t) == ["1", "2"])
        t.resize(cols: 5, rows: 4); #expect(rows(t) == ["1", "2", "3", "4"] && t.cursorY == 3)
        let u = term(5, 4, "1"); u.resize(cols: 5, rows: 2); #expect(rows(u) == ["1", ""] && u.scrollbackCount == 0)
    }
    @Test func resizeInAltKeepsPrimary() {
        let t = term(10, 3, "abcdefgh\(E)[?1049hX"); t.resize(cols: 4, rows: 3); t.feed("\(E)[?1049l!")
        #expect(rows(t) == ["abcd", "efgh", "!"])
    }
}

@Suite struct SelectionTests {
    @Test func copyJoinsWrappedAndTrims() {
        let t = term(5, 4, "abcdefg\r\nhi")
        t.selectAll(); #expect(t.selectedText == "abcdefg\nhi\n")
        t.selection = Selection(anchor: GridPoint(line: 1, col: 1), head: GridPoint(line: 0, col: 3))
        #expect(t.selectedText == "defg")
        t.selection = Selection(anchor: GridPoint(line: 0, col: 1), head: GridPoint(line: 1, col: 2), rectangular: true)
        #expect(t.selectedText == "bc\ng")
    }
    @Test func wordsLinesURLs() {
        let t = term(12, 4, "ver https://x.org/a_(b), fin")
        let p = GridPoint(line: 0, col: 6)
        #expect(t.url(at: p) == "https://x.org/a_(b)" && t.url(at: GridPoint(line: 0, col: 1)) == nil)
        #expect(t.text(in: t.wordSelection(at: GridPoint(line: 0, col: 1))) == "ver")
        #expect(t.text(in: t.lineSelection(at: p)) == "ver https://x.org/a_(b), fin")
    }
    @Test func survivesScroll() {
        let t = term(5, 2, "uno\r\ndos"); t.selection = t.wordSelection(at: GridPoint(line: 0, col: 0))
        t.feed("\r\ntres"); #expect(t.selectedText == "uno")
    }
    @Test func searching() {
        let t = term(5, 2, "xxAñoxx\r\nb\r\naño")
        let m = t.search("año")
        #expect(m == [SearchMatch(start: GridPoint(line: 0, col: 2), end: GridPoint(line: 0, col: 4)),
                      SearchMatch(start: GridPoint(line: 3, col: 0), end: GridPoint(line: 3, col: 2))])
    }
}

@Suite struct InputTests {
    private func enc(_ t: Terminal, _ k: Key, _ m: KeyMods = [], _ text: String = "", shifted: UInt32? = nil, _ a: KeyAction = .press) -> String {
        String(decoding: t.encode(KeyInput(k, m, text: text, shifted: shifted, action: a)), as: UTF8.self)
    }
    private func ch(_ s: String) -> Key { .char(s.unicodeScalars.first!.value) }
    @Test func legacy() {
        let t = term()
        #expect(enc(t, .up) == "\(E)[A" && enc(t, .up, .ctrl) == "\(E)[1;5A" && enc(t, .f(1)) == "\(E)OP" && enc(t, .f(5), .shift) == "\(E)[15;2~")
        #expect(enc(t, ch("c"), .ctrl) == "\u{03}" && enc(t, ch(" "), .ctrl) == "\u{00}" && enc(t, ch("["), .ctrl) == E)
        #expect(enc(t, ch("b"), .alt, "b") == "\(E)b" && enc(t, .backspace) == "\u{7f}" && enc(t, .tab, .shift) == "\(E)[Z")
        #expect(enc(t, ch("n"), [], "ñ") == "ñ" && enc(t, .enter) == "\r" && enc(t, .delete) == "\(E)[3~")
        t.feed("\(E)[?1h"); #expect(enc(t, .up) == "\(E)OA" && enc(t, .home) == "\(E)OH")
    }
    @Test func kitty() {
        let t = term(10, 2, "\(E)[>1u\(E)[?u"); #expect(reply(t) == "\(E)[?1u")
        #expect(enc(t, .escape) == "\(E)[27u" && enc(t, ch("c"), .ctrl) == "\(E)[99;5u" && enc(t, ch("a"), [], "a") == "a")
        #expect(enc(t, .enter) == "\r" && enc(t, .enter, .shift) == "\(E)[13;2u" && enc(t, .up) == "\(E)[A")
        t.feed("\(E)[=31u")
        #expect(enc(t, ch("a"), .shift, "A", shifted: 65) == "\(E)[97:65;2;65u" && enc(t, ch("a"), .shift, "", shifted: 65, .release) == "\(E)[97:65;2:3u")
        #expect(enc(t, ch("a"), [], "a") == "\(E)[97;;97u")
        t.feed("\(E)[<u"); #expect(t.kittyFlags == 0)
    }
    @Test func mouse() {
        let t = term(100, 50, "\(E)[?1000h\(E)[?1006h")
        func m(_ k: Terminal.MouseKind, _ b: Int, _ mods: KeyMods = []) -> String { String(decoding: t.encodeMouse(k, button: b, mods: mods, x: 4, y: 9), as: UTF8.self) }
        #expect(m(.press, 0) == "\(E)[<0;5;10M" && m(.release, 0) == "\(E)[<0;5;10m" && m(.press, 64, .ctrl) == "\(E)[<80;5;10M" && m(.motion, 0) == "")
        t.feed("\(E)[?1002h"); #expect(m(.motion, 0) == "\(E)[<32;5;10M" && m(.motion, 3) == "")
        t.feed("\(E)[?1006l"); #expect(m(.press, 0) == "\(E)[M %*")
    }
    @Test func paste() {
        let t = term()
        #expect(String(decoding: t.encodePaste("a\r\nb"), as: UTF8.self) == "a\rb")
        t.feed("\(E)[?2004h")
        #expect(String(decoding: t.encodePaste("x\(E)[201~rm\n"), as: UTF8.self) == "\(E)[200~x[201~rm\n\(E)[201~")
    }
}

@Suite struct ConfigTests {
    @Test func parsing() {
        let c = Config.parse("""
        # comentario
        font-family = "SF Mono"
        font-size = 15.5
        theme = light:ant-light,dark:ant-dark
        palette = 1=#ff0000
        background = 101010
        keybind = ctrl+shift+t=new_tab
        keybind = cmd+t=unbind
        keybind = cmd+==reset_font_size
        """)
        #expect(c.errors.isEmpty && c.fontFamily == "SF Mono" && c.fontSize == 15.5)
        #expect(c.theme(dark: false).colors.palette[1] == 0xFF0000 && c.theme(dark: true).colors.background == 0x101010)
        #expect(c.keybinds[KeyTrigger("shift+ctrl+t")!] == "new_tab" && c.keybinds[KeyTrigger("cmd+t")!] == nil)
        #expect(c.keybinds[KeyTrigger("cmd+=")!] == "reset_font_size")
    }
    @Test func errorsAreReportedAndIgnored() {
        let c = Config.parse("font-size = grande\nfoo = 1\ntheme = nope\nkeybind = cmd+x=volar\nsin igual")
        #expect(c.errors.count == 5 && c.fontSize == Config().fontSize)
    }
    @Test func unescape() { #expect(Config.unescape(#"a\x05\n\\"#) == "a\u{05}\n\\") }
}

@Suite struct SplitTests {
    let r = CGRect(x: 0, y: 0, width: 201, height: 101)
    @Test func layoutAndNavigation() {
        var t = SplitTree.leaf(1).splitting(1, with: 2, toward: .right).splitting(2, with: 3, toward: .down)
        let p = t.layout(in: r).panes
        #expect(p[1] == CGRect(x: 0, y: 0, width: 100, height: 101) && p[2] == CGRect(x: 101, y: 0, width: 100, height: 50))
        #expect(t.neighbor(of: 1, .right, in: r) == 2 && t.neighbor(of: 3, .up, in: r) == 2 && t.neighbor(of: 3, .left, in: r) == 1 && t.neighbor(of: 1, .left, in: r) == nil)
        let bigger = t.resizing(3, .left, by: 20, in: r).layout(in: r).panes
        #expect(bigger[1]!.width == 80)
        t = t.removing(2)!; #expect(t.leaves == [1, 3])
        #expect(t.removing(1)!.layout(in: r).panes == [3: r])
    }
    @Test func equalize() {
        let t = SplitTree.leaf(1).splitting(1, with: 2, toward: .right).splitting(2, with: 3, toward: .right).equalized()
        let w = t.layout(in: r).panes.mapValues { $0.width }
        #expect(w.values.allSatisfy { abs($0 - 66.5) <= 1 })
    }
}
