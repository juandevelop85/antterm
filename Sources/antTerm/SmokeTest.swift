import AppKit
import GitKit
import TerminalCore

/// Prueba de extremo a extremo dentro de la app real: ventana, NSEvent, PTY, Metal.
/// `antTerm --smoke-test <carpeta>` guarda capturas y sale con 0 o 1.
/// Usa un portapapeles privado para no tocar el del usuario.
final class SmokeTest {
    private let dir: String
    private var failures = 0
    init(_ d: String) { dir = d }

    func run() {
        try? FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
        TerminalView.pasteboard = NSPasteboard(name: .init("dev.antterm.smoke"))
        // Desde el run loop y no desde GCD: la cola principal no es reentrante y `pump` debe poder vaciarla.
        RunLoop.main.perform { [self] in
            steps()
            TerminalView.pasteboard.releaseGlobally()
            print(failures == 0 ? "HUMO: OK" : "HUMO: \(failures) fallo(s)")
            fflush(stdout)
            AppDelegate.shared.controllers.flatMap(\.panes).forEach { $0.shutdown() }
            pump(0.2)
            exit(failures == 0 ? 0 : 1)
        }
    }

    private func pump(_ s: Double) { RunLoop.main.run(until: Date().addingTimeInterval(s)) }
    private func check(_ what: String, _ ok: Bool) {
        print("\(ok ? "✔" : "✘") \(what)"); if !ok { failures += 1; print(view.session.withTerminal { $0.screenText }) }
        fflush(stdout)
    }
    private func wait(_ what: String, _ timeout: Double = 6, _ c: () -> Bool) {
        let end = Date().addingTimeInterval(timeout)
        while !c() && Date() < end { pump(0.02) }
        check(what, c())
    }
    private var app: AppDelegate { .shared }
    private var ctl: TerminalWindowController { app.controllers.last! }
    private var view: TerminalView { ctl.active! }
    private func shows(_ s: String) -> Bool { view.session.withTerminal { $0.screenText.contains(s) } }

    private func key(_ chars: String, _ code: UInt16, _ mods: NSEvent.ModifierFlags = []) {
        let w = view.window!
        for t in [NSEvent.EventType.keyDown, .keyUp] {
            let e = NSEvent.keyEvent(with: t, location: .zero, modifierFlags: mods, timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: w.windowNumber,
                                     context: nil, characters: chars, charactersIgnoringModifiers: chars, isARepeat: false, keyCode: code)!
            if t == .keyDown, !mods.isDisjoint(with: [.command, .control]), w.performKeyEquivalent(with: e) { continue }
            w.sendEvent(e)
        }
    }
    private func type(_ s: String) { view.insertText(s, replacementRange: NSRange(location: NSNotFound, length: 0)) }
    private func run(_ s: String) { type(s); key("\r", 36) }
    private func mouse(_ t: NSEvent.EventType, _ col: Int, _ row: Int, clicks: Int = 1) {
        let v = view, size = v.contentSize(cols: 1, rows: 1), px = v.config.paddingX, py = v.config.paddingY
        let p = NSPoint(x: px + (CGFloat(col) + 0.5) * (size.width - 2 * px), y: py + (CGFloat(row) + 0.5) * (size.height - 2 * py))
        let e = NSEvent.mouseEvent(with: t, location: v.convert(p, to: nil), modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                               windowNumber: v.window!.windowNumber, context: nil, eventNumber: 0, clickCount: clicks, pressure: 1)!
        // Si la app no está activa, macOS consume el primer clic para activarla: se entrega a la vista.
        if v.window!.isKeyWindow { v.window!.sendEvent(e); return }
        switch t {
        case .leftMouseDown: v.mouseDown(with: e)
        case .leftMouseDragged: v.mouseDragged(with: e)
        default: v.mouseUp(with: e)
        }
    }
    private func shot(_ name: String) {
        pump(0.1)
        guard let img = view.snapshot(), let png = NSBitmapImageRep(cgImage: img).representation(using: .png, properties: [:]) else { check("captura \(name)", false); return }
        try? png.write(to: URL(fileURLWithPath: dir + "/\(name).png"))
    }

    private func panelShot(_ name: String) {
        pump(0.4)
        let v = ctl.root.side
        guard let r = v.bitmapImageRepForCachingDisplay(in: v.bounds) else { return }
        v.cacheDisplay(in: v.bounds, to: r)
        try? r.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: dir + "/\(name).png"))
    }

    /// Repositorio temporal con remoto en disco y un `gh` simulado: nada sale del equipo.
    private func gitSteps() {
        let fm = FileManager.default, base = NSTemporaryDirectory() + "ant-humo-\(getpid())", work = base + "/tienda"
        try? fm.createDirectory(atPath: work, withIntermediateDirectories: true)
        defer { try? fm.removeItem(atPath: base) }
        for (k, v) in ["GIT_CONFIG_GLOBAL": "/dev/null", "GIT_AUTHOR_NAME": "Ana", "GIT_AUTHOR_EMAIL": "a@example.com", "GIT_COMMITTER_NAME": "Ana", "GIT_COMMITTER_EMAIL": "a@example.com"] { setenv(k, v, 1) }
        let script = """
        git init -q -b main && git init -q --bare ../remoto.git && git remote add origin ../remoto.git
        c() { echo "$1" >> "$2"; git add -A; git commit -qm "$1"; }
        c 'Estructura inicial' LEEME.md; c 'Catálogo de productos' catalogo.swift; git tag v1.0; git push -q -u origin main
        git switch -qc arreglo main; c 'Corrige redondeo de precios' precios.swift; c 'Prueba del redondeo' pruebas.swift
        git switch -q main; c 'Actualiza dependencias' deps.txt; git merge -q --no-ff -m 'Fusiona arreglo inicial' arreglo~1
        git switch -qc feature/carrito main~1; c 'Añade carrito' carrito.swift; c 'Total con impuestos' carrito.swift
        echo cambio >> carrito.swift; echo nuevo > cupones.swift; echo '- guía' >> LEEME.md
        """
        let r = Command.run("/bin/sh", ["-c", script], in: work); check("repositorio de prueba \(r.err)", r.ok)
        let g = ctl.git
        func git(_ a: String...) -> String { Command.run(Command.find("git")!, a, in: work).line }
        func idle() -> Bool { g.busy == nil }
        var f = view.window!.frame; f.size.width = 1200; f.size.height = 760; view.window!.setFrame(f, display: true)
        check("sin repo no hay panel", !ctl.root.isSideVisible)
        let cols = view.cols
        run("cd '\(work)'"); wait("el panel aparece al entrar en el repo") { ctl.root.isSideVisible && g.snap.branch == "feature/carrito" }
        check("el terminal cede sitio y el PTY se entera", view.cols < cols)
        check("detecta el origen de la rama", g.snap.base?.name == "main" && g.snap.base?.ahead == 2 && g.snap.base?.behind == 2)
        check("el foco sigue en el terminal", view.window?.firstResponder === view)
        panelShot("5-git-origen")
        g.scope = .all; wait("grafo de todas las ramas") { g.snap.commits.contains { $0.subject == "Prueba del redondeo" } && g.rows.contains { $0.width > 1 } }

        // Cherry-pick de dos commits elegidos en el grafo
        g.selection = Set(g.snap.commits.filter { ["Corrige redondeo de precios", "Prueba del redondeo"].contains($0.subject) }.map(\.id))
        panelShot("6-git-seleccion")
        g.cherryPick(g.selected); wait("cherry-pick múltiple en orden") { idle() && git("log", "-2", "--format=%s") == "Prueba del redondeo\nCorrige redondeo de precios" }

        // Commit escribiendo en el panel
        g.tab = .changes; wait("detecta los cambios") { g.snap.changes.count == 3 }
        g.stage(g.snap.changes.filter { $0.path != "LEEME.md" }); wait("prepara archivos") { idle() && g.snap.staged.count == 2 }
        func editor(_ v: NSView) -> NSTextView? { v as? NSTextView ?? v.subviews.lazy.compactMap(editor).first }
        if let t = editor(ctl.root.side) {
            view.window!.makeFirstResponder(t); t.insertText("Añade cupones", replacementRange: t.selectedRange()); pump(0.1)
            panelShot("7-git-cambios")
            key("\r", 36, .command)
        } else { check("campo de mensaje", false) }
        wait("⌘↩ confirma lo preparado") { idle() && git("log", "-1", "--format=%s") == "Añade cupones" && g.snap.changes.map(\.path) == ["LEEME.md"] && g.message.isEmpty }
        ctl.focus(view)

        // Un cambio hecho desde el terminal llega solo al panel
        run("git commit -qam 'Desde el terminal'"); wait("refleja commits hechos en el terminal") { g.snap.commits.contains { $0.subject == "Desde el terminal" } && g.snap.changes.isEmpty }

        // Conflicto
        _ = Command.run("/bin/sh", ["-c", "git switch -qc choque main~1 && echo otro > carrito.swift && git add -A && git commit -qm 'Choca' && git switch -q feature/carrito"], in: work)
        g.scope = .compare("choque"); wait("comparar con otra rama") { g.snap.branch == "feature/carrito" && g.snap.commits.contains { $0.subject == "Choca" } }
        g.cherryPick(g.snap.commits.filter { $0.subject == "Choca" }); wait("conflicto visible") { idle() && g.snap.operation == .cherryPick && g.snap.conflicts == 1 && g.notice?.isError == true }
        panelShot("8-git-conflicto")
        GitPanelModel.autoAnswer = "x"
        g.resolve(.abort); wait("abortar lo deja limpio") { idle() && g.snap.operation == nil && g.snap.changes.isEmpty }

        // Push a un remoto en disco y PR con `gh` simulado
        g.push(); wait("publicar rama") { idle() && g.snap.isPublished && !git("ls-remote", "origin", "refs/heads/feature/carrito").isEmpty }
        let fake = base + "/gh", state = base + "/pr"
        try? """
        #!/bin/sh
        if [ "$2" = create ]; then cat > '\(state)'; echo https://github.com/ana/tienda/pull/12; exit 0; fi
        if [ -f '\(state)' ]; then echo '{"number":12,"title":"Carrito","state":"OPEN","url":"https://github.com/ana/tienda/pull/12","isDraft":false,"baseRefName":"main","reviewDecision":"REVIEW_REQUIRED","statusCheckRollup":[{"conclusion":"SUCCESS"},{"conclusion":"SUCCESS"},{"status":"IN_PROGRESS","conclusion":""}]}'
        else echo 'no pull requests found for branch' >&2; exit 1; fi
        """.write(toFile: fake, atomically: true, encoding: .utf8); chmod(fake, 0o755)
        let realGH = GitHubCLI.path; GitHubCLI.path = fake
        // La URL parece de GitHub, pero el push va al disco.
        _ = git("remote", "set-url", "origin", "https://github.com/ana/tienda.git"); _ = git("remote", "set-url", "--push", "origin", base + "/remoto.git")
        g.tab = .pr; g.refresh(); wait("rama sin PR") { g.pr == .none }
        panelShot("9-git-pr-nueva")
        g.prTitle = "Carrito"; g.createPR(); wait("crear PR") { if case .found(let p) = g.pr { return idle() && p.number == 12 && p.passed == 2 }; return false }
        panelShot("10-git-pr")
        GitHubCLI.path = realGH; GitPanelModel.autoAnswer = nil

        app.perform("toggle_git_panel"); check("⌘⌥G oculta el panel", !ctl.root.isSideVisible && view.cols == cols)
        app.perform("toggle_git_panel"); check("⌘⌥G lo muestra", ctl.root.isSideVisible)
        app.perform("toggle_git_panel"); run("cd /usr/share"); pump(0.6)
    }

    private func steps() {
        app.reload(Config.parse("command = env PS1='ant%% ' /bin/zsh -f -i\nworking-directory = /usr/share\nwindow-width = 90\nwindow-height = 28\ncursor-style-blink = false\nconfirm-close-surface = false"))
        app.perform("new_window")
        NSApp.activate()
        wait("el shell muestra el prompt") { shows("ant%") }
        run("tty; stty size; echo $((6*7))-ñ-日本")
        wait("entrada, salida y UTF-8") { shows("42-ñ-日本") && shows("/dev/ttys") }
        check("tamaño inicial del PTY", shows("28 90"))

        // Teclas reales a través de NSEvent
        type("echo abX"); key("\u{7f}", 51); type("c"); key("\r", 36)
        wait("retroceso e intro") { shows("\nabc") }
        run("sleep 50"); pump(0.3); key("\u{3}", 8, .control)
        run("echo st=$?"); wait("Ctrl+C interrumpe") { shows("st=130") }
        view.setMarkedText("´", selectedRange: NSRange(location: 1, length: 0), replacementRange: NSRange(location: NSNotFound, length: 0))
        check("tecla muerta en composición", view.hasMarkedText())
        type("á"); wait("tecla muerta resuelta") { !view.hasMarkedText() && shows("ant% á") }
        key("\u{15}", 32, .control)

        run("clear; for i in {0..15}; do print -nP \"%K{$i}  %k\"; done; echo; for i in {0..71}; do printf '\\e[48;2;%d;%d;%dm ' $((255-i*3)) $((i*3)) 160; done; printf '\\e[0m\\n'")
        run("printf '\\e[1mnegrita\\e[0m \\e[3mcursiva\\e[0m \\e[4msubrayado\\e[0m \\e[4:3;58:2::255:80:80mondulado\\e[0m \\e[9mtachado\\e[0m \\e[7minverso\\e[0m \\e[2mtenue\\e[0m\\n'")
        run("print '┌──┬──┐ ╔══╦══╗ ╭──╮ ┏━┳━┓ █▓▒░ ▁▂▃▄▅▆▇█ ⣿⡇⠿\\n│  │  │ ║  ║  ║ │  │ ┃ ┃ ┃ ▌▐▀▄ \\n├──┼──┤ ╠══╬══╣ ╰──╯ ┣━╋━┫\\n└──┴──┘ ╚══╩══╝ ╒╤╕╓╥╖ ┗━┻━┛'; echo '日本語 한국어 😀 👨‍👩‍👧 🇪🇸 👍🏽 é ñ → λ'")
        wait("colores y Unicode") { shows("👨‍👩‍👧") && shows("╬") }
        shot("1-colores")

        // Selección con ratón y portapapeles
        run("clear; echo copiar esto"); wait("texto para copiar") { view.session.withTerminal { $0.rowText(0) == "copiar esto" } }
        mouse(.leftMouseDown, 0, 0); mouse(.leftMouseDragged, 5, 0); mouse(.leftMouseUp, 5, 0)
        key("c", 8, .command)
        check("copiar con arrastre y ⌘C", TerminalView.pasteboard.string(forType: .string) == "copiar")
        mouse(.leftMouseDown, 8, 0, clicks: 2); mouse(.leftMouseUp, 8, 0, clicks: 2); key("c", 8, .command)
        check("doble clic selecciona palabra", TerminalView.pasteboard.string(forType: .string) == "esto")
        TerminalView.pasteboard.clearContents(); TerminalView.pasteboard.setString("echo uno\necho dos", forType: .string)
        key("v", 9, .command); wait("⌘V pega sin ejecutar") { shows("echo dos") && !shows("\nuno") }
        key("\r", 36); wait("lo pegado se ejecuta con intro") { shows("\nuno\ndos") }

        // Historial y búsqueda
        run("clear; seq 1 3000"); wait("salida larga") { shows("\n3000") }
        app.perform("scroll_page_up"); check("desplazar historial", view.session.withTerminal { $0.viewOffset > 0 })
        shot("2-historial")
        app.perform("start_search"); pump(0.1)
        (view.window?.firstResponder as? NSTextView)?.insertText("1234", replacementRange: NSRange(location: NSNotFound, length: 0)); pump(0.2)
        check("búsqueda encuentra 1234", view.session.withTerminal { t in (0..<t.rows).contains { Terminal.visible(t, $0).contains("1234") } })
        view.endSearch(); app.perform("scroll_to_bottom")

        // Programa a pantalla completa con ratón y redimensionado
        run("vim -u NONE -i NONE -n -c 'set mouse=a ttymouse=sgr number' -c 'syntax on' /etc/zshrc")
        pump(0.1); wait("vim en pantalla alternativa") { view.session.withTerminal { $0.isAlt && $0.modes.mouse != .off } && shows("  1 ") }
        mouse(.leftMouseDown, 10, 4); mouse(.leftMouseUp, 10, 4)
        run(":echo 'L' . line('.')"); wait("clic de ratón en vim") { shows("L5") }
        var f = view.window!.frame; f.size.width += 160; f.size.height += 90; view.window!.setFrame(f, display: true); pump(0.2)
        let (c, r) = (view.cols, view.rows)
        run(":echo &columns 'x' &lines"); wait("vim ve el nuevo tamaño (\(c)x\(r))") { shows("\(c) x \(r)") && c > 90 }
        shot("3-vim")
        run(":q!"); wait("al salir vuelve el historial") { view.session.withTerminal { !$0.isAlt } && shows("ant%") }

        // Divisiones
        run("cd /usr/lib"); pump(0.3)
        key("d", 2, .command); wait("⌘D divide") { ctl.panes.count == 2 && shows("ant%") }
        run("pwd; stty size"); wait("el panel hereda el directorio") { shows("\n/usr/lib") }
        check("el PTY conoce el tamaño del panel", shows("\(view.rows) \(view.cols)") && view.cols < c)
        let right = view
        app.perform("new_split:down"); wait("división vertical") { ctl.panes.count == 3 && shows("ant%") }
        app.perform("goto_split:left"); check("navegar entre paneles", ctl.active !== right && ctl.active === ctl.panes[0])
        app.perform("toggle_split_zoom"); pump(0.1); check("ampliar panel", view.cols == c); app.perform("toggle_split_zoom"); pump(0.1)
        run("exit"); wait("exit cierra solo su panel") { ctl.panes.count == 2 }

        // Pestañas
        let first = ctl
        key("t", 17, .command); wait("⌘T abre pestaña") { app.controllers.count == 2 && first.window?.tabGroup?.windows.count == 2 && shows("ant%") }
        app.perform("previous_tab"); pump(0.1); check("cambiar de pestaña", first.window?.tabGroup?.selectedWindow === first.window)
        let pid = ctl.active!.session.pid
        ctl.window?.close(); wait("cerrar pestaña termina su shell") { app.controllers.count == 1 && kill(pid, 0) != 0 }

        gitSteps()

        // Tamaño de letra y rendimiento
        let before = view.cols; key("+", 24, .command); app.perform("increase_font_size:3"); pump(0.1)
        check("aumentar letra reduce columnas", view.cols < before); app.perform("reset_font_size")
        let t0 = Date(); run("clear; seq 1 400000; echo FIN"); wait("avalancha de 400 000 líneas", 15) { shows("\nFIN") }
        print(String(format: "  avalancha: %.2f s", Date().timeIntervalSince(t0)))
        let t1 = CACurrentMediaTime(); for _ in 0..<200 { view.session.withTerminal { view.renderer.build($0, FrameState()) } }
        print(String(format: "  construir fotograma: %.3f ms", (CACurrentMediaTime() - t1) * 5))
    }
}

extension Terminal {
    static func visible(_ t: Terminal, _ row: Int) -> String { t.line(abs: t.viewTopAbs + row)?.cells.map(\.text).joined() ?? "" }
}
