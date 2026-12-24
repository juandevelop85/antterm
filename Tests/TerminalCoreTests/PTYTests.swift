import Foundation
import Testing
@testable import TerminalCore

/// Programas reales dentro de un PTY real.
private final class Harness {
    let s: Session
    let exit = DispatchSemaphore(value: 0)
    var code: Int32 = -1
    init(_ cmd: [String], cols: Int = 80, rows: Int = 24, env: [String: String] = [:]) throws {
        var o = Session.Options()
        o.command = cmd; o.cols = cols; o.rows = rows; o.directory = NSTemporaryDirectory()
        o.environment = env.merging(["LANG": "en_US.UTF-8"]) { a, _ in a }
        s = try Session(o)
        s.onExit = { [self] in code = $0; exit.signal() }
        s.start()
    }
    var screen: String { s.withTerminal { $0.screenText } }
    func wait(_ what: String, _ timeout: Double = 8, _ cond: (Terminal) -> Bool) -> Bool {
        let end = Date().addingTimeInterval(timeout)
        while Date() < end { if s.withTerminal(cond) { return true }; usleep(10_000) }
        Issue.record("Tiempo agotado: \(what)\n\(screen)")
        return false
    }
    func waitText(_ t: String) -> Bool { wait(t) { $0.screenText.contains(t) } }
    func waitExit() -> Int32? { exit.wait(timeout: .now() + 8) == .success ? code : nil }
    deinit { s.terminate() }
}
private let zsh = ["/bin/zsh", "-f", "-i"]

@Suite struct PTYTests {
    @Test func shellInteractive() throws {
        let h = try Harness(zsh, env: ["PS1": "LISTO> "])
        #expect(h.waitText("LISTO>"))
        h.s.write("tty; echo $((6*7)) $TERM ñandú日本; stty size\r")
        #expect(h.waitText("/dev/ttys") && h.waitText("42 xterm-256color ñandú日本") && h.waitText("24 80"))
        h.s.resize(cols: 101, rows: 33, cellPixels: (8, 16))
        h.s.write("stty size\r"); #expect(h.waitText("33 101"))
        h.s.write("exit 7\r"); #expect(h.waitExit() == 7)
    }
    @Test func ctrlCAndEditing() throws {
        let h = try Harness(zsh, env: ["PS1": "LISTO> "])
        #expect(h.waitText("LISTO>"))
        h.s.write("sleep 100\r")
        usleep(300_000); #expect(h.s.isBusy)
        h.s.send(KeyInput(.char(0x63), .ctrl)); h.s.write("echo st=$?\r")
        #expect(h.waitText("st=130") && !h.s.isBusy)
        h.s.write("echo abX"); h.s.send(KeyInput(.backspace)); h.s.write("c\r"); #expect(h.waitText("\nabc"))
        h.s.send(KeyInput(.up)); #expect(h.wait("historial") { $0.rowText($0.cursorY).hasSuffix("echo abc") })
    }
    @Test func bracketedPasteInZsh() throws {
        let h = try Harness(zsh, env: ["PS1": "LISTO> "])
        #expect(h.waitText("LISTO>") && h.wait("2004") { $0.modes.bracketedPaste })
        h.s.paste("echo uno\necho dos"); #expect(h.waitText("echo dos"))
        usleep(100_000); #expect(!h.screen.contains("\nuno")) // pegar no ejecuta
        h.s.write("\r"); #expect(h.waitText("\nuno\ndos"))
    }
    @Test func vim() throws {
        let h = try Harness(["/usr/bin/vim", "-u", "NONE", "-i", "NONE", "-n"])
        #expect(h.wait("alt") { $0.isAlt } && h.waitText("~"))
        h.s.write("ihola ñ 日本"); h.s.send(KeyInput(.escape)); h.s.write("yyp:set number\r")
        #expect(h.waitText("  2 hola ñ 日本"))
        h.s.resize(cols: 60, rows: 12, cellPixels: (8, 16)); h.s.write(":echo &columns &lines\r"); #expect(h.waitText("60 12"))
        h.s.write(":q!\r"); #expect(h.waitExit() == 0); #expect(h.s.withTerminal { !$0.isAlt })
    }
    @Test(.enabled(if: access("/opt/homebrew/bin/nvim", X_OK) == 0)) func neovim() throws {
        let h = try Harness(["/opt/homebrew/bin/nvim", "--clean", "-n", "-i", "NONE"])
        #expect(h.wait("alt") { $0.isAlt } && h.waitText("~"))
        h.s.write("iprueba"); h.s.send(KeyInput(.escape)); h.s.write(":echo 'tc' &termguicolors\r"); #expect(h.waitText("tc 1") && h.screen.contains("prueba"))
        h.s.send(KeyInput(.char(0x77), .ctrl)); h.s.write("v"); #expect(h.wait("split") { $0.rowText(0).contains("│") })
        h.s.write(":qa!\r"); #expect(h.waitExit() == 0)
    }
    @Test func less() throws {
        let f = NSTemporaryDirectory() + "ant-less-\(getpid()).txt"
        try (1...200).map { "linea \($0)" }.joined(separator: "\n").write(toFile: f, atomically: true, encoding: .utf8)
        defer { try? FileManager.default.removeItem(atPath: f) }
        let h = try Harness(["/usr/bin/less", f], env: ["LESSHISTFILE": "-"])
        #expect(h.waitText("linea 23")); h.s.send(KeyInput(.pageDown)); #expect(h.waitText("linea 46"))
        h.s.write("/linea 150\r"); #expect(h.wait("150") { $0.rowText(0) == "linea 150" })
        h.s.write("q"); #expect(h.waitExit() == 0)
    }
    @Test func top() throws {
        let h = try Harness(["/usr/bin/top", "-s", "1"])
        #expect(h.waitText("Processes:") && h.waitText("COMMAND")); h.s.write("q"); #expect(h.waitExit() == 0)
    }
    @Test func cursesPython() throws {
        let py = "import curses\ndef m(s):\n curses.mousemask(-1); s.keypad(1); s.box(); s.addstr(1,2,'curses ok'); s.refresh()\n while 1:\n  k=s.getch()\n  if k==ord('q'): return\n  s.addstr(2,2,curses.keyname(k).decode()+'      '); s.refresh()\ncurses.wrapper(m)"
        let h = try Harness(["/usr/bin/env", "python3", "-c", py])
        #expect(h.waitText("curses ok") && h.screen.contains("┌─"))
        h.s.send(KeyInput(.left)); #expect(h.waitText("KEY_LEFT")); h.s.send(KeyInput(.f(5))); #expect(h.waitText("KEY_F(5)"))
        h.s.write("q"); #expect(h.waitExit() == 0)
    }
    @Test func floodKeepsLastLines() throws {
        let h = try Harness(["/usr/bin/seq", "1", "200000"]); #expect(h.waitExit() == 0)
        h.s.withTerminal { t in #expect(t.scrollbackCount == 10_000 && t.rowText(22) == "200000") }
    }
    @Test func bigPasteDoesNotDeadlock() throws {
        let h = try Harness(["/bin/sh", "-c", "stty raw -echo; echo go; head -c 300000 | wc -c"])
        #expect(h.waitText("go")); h.s.write([UInt8](repeating: 97, count: 300_000)); #expect(h.waitText("300000"))
    }
    @Test func cwdAndTerminate() throws {
        let h = try Harness(zsh, env: ["PS1": "LISTO> "]); #expect(h.waitText("LISTO>"))
        h.s.write("cd /usr/share; echo ya\r"); #expect(h.waitText("\nya") && h.s.workingDirectory == "/usr/share")
        h.s.terminate(); #expect(h.waitExit() != nil)
    }
    /// Al terminar el proceso no debe quedar nada: ni la sesión, ni su terminal, ni el PTY.
    @Test func sessionIsReleasedOnExit() throws {
        weak var session: Session?
        var fd = [Int32](repeating: 0, count: 2)
        for _ in 0..<20 {
            var o = Session.Options(); o.command = ["/bin/echo", "hola"]
            let done = DispatchSemaphore(value: 0), s = try Session(o); session = s
            s.onExit = { _ in done.signal() }; s.start()
            #expect(done.wait(timeout: .now() + 8) == .success)
        }
        let end = Date().addingTimeInterval(3)
        while session != nil, Date() < end { usleep(10_000) }
        #expect(session == nil)
        #expect(pipe(&fd) == 0 && fd[1] < 200); close(fd[0]); close(fd[1])
    }
    /// Las opciones llegan enteras al motor y los errores vuelven.
    @Test func startupErrorsAndOptions() throws {
        var o = Session.Options(); o.command = ["/bin/sh", "-c", "pwd; echo \"$A|$LANG\"; stty size"]; o.directory = "/usr/share"
        o.environment = ["A": "ñ 日本", "LANG": "C"]; o.cols = 77; o.rows = 11
        let done = DispatchSemaphore(value: 0), s = try Session(o); s.onExit = { _ in done.signal() }; s.start(); done.wait()
        #expect(s.withTerminal { $0.screenText }.hasPrefix("/usr/share\nñ 日本|C\n11 77"))
        #expect(!s.isBusy && s.workingDirectory == nil && s.foregroundName == nil)
        o.command = ["/bin/echo", "a\0b"]; #expect(throws: SessionError.self) { try Session(o) }
    }
    @Test func badCommand() throws { let h = try Harness(["/no/existe"]); #expect(h.waitExit() == 127) }
}
