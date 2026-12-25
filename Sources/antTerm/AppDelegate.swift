import AppKit
import TerminalCore

final class AppDelegate: NSObject, NSApplicationDelegate, NSMenuItemValidation {
    static let shared = AppDelegate()
    private(set) var controllers: [TerminalWindowController] = []
    private(set) var config = Config()
    var smokeDirectory: String?
    private var appearance: NSKeyValueObservation?

    func applicationDidFinishLaunching(_ n: Notification) {
        guard Renderer.isAvailable else {
            let a = NSAlert(); a.messageText = "antTerm necesita Metal"; a.informativeText = "No se pudo inicializar la GPU."; a.runModal()
            exit(1)
        }
        // Repetición de teclas en lugar del menú de acentos; solo en memoria.
        UserDefaults.standard.register(defaults: ["ApplePressAndHoldEnabled": false])
        config = Config.load()
        buildMenus()
        appearance = NSApp.observe(\.effectiveAppearance) { [weak self] _, _ in
            DispatchQueue.main.async { self?.controllers.flatMap(\.panes).forEach { $0.appearanceChanged() } }
        }
        if let dir = smokeDirectory { SmokeTest(dir).run(); return }
        perform("new_window")
        NSApp.activate()
        showErrors()
    }
    func applicationShouldTerminateAfterLastWindowClosed(_ a: NSApplication) -> Bool { false }
    func applicationShouldHandleReopen(_ a: NSApplication, hasVisibleWindows v: Bool) -> Bool { if !v { perform("new_window") }; return true }
    func applicationSupportsSecureRestorableState(_ a: NSApplication) -> Bool { true }
    func applicationShouldTerminate(_ a: NSApplication) -> NSApplication.TerminateReply {
        let busy = controllers.flatMap(\.busyPanes)
        if smokeDirectory == nil, config.confirmClose, !busy.isEmpty {
            let al = NSAlert()
            al.messageText = "¿Salir de antTerm?"
            al.informativeText = "Hay \(busy.count) proceso(s) en ejecución que se terminarán."
            al.addButton(withTitle: "Salir"); al.addButton(withTitle: "Cancelar")
            if al.runModal() != .alertFirstButtonReturn { return .terminateCancel }
        }
        controllers.flatMap(\.panes).forEach { $0.shutdown() }
        return .terminateNow
    }

    func remove(_ c: TerminalWindowController) { controllers.removeAll { $0 === c } }
    var current: TerminalWindowController? {
        (NSApp.keyWindow ?? NSApp.mainWindow)?.windowController as? TerminalWindowController ?? controllers.last
    }

    // MARK: Acciones

    func perform(_ action: String, from source: TerminalWindowController? = nil) {
        let c = source ?? current
        switch action {
        case "new_window": open(tabOf: nil, from: c)
        case "new_tab": open(tabOf: c?.window, from: c)
        case "quit": NSApp.terminate(nil)
        case "open_config": openConfig()
        case "reload_config": reload()
        default: c?.perform(action)
        }
    }
    private func open(tabOf host: NSWindow?, from c: TerminalWindowController?) {
        do {
            let new = try TerminalWindowController(config: config, directory: c?.active?.session.workingDirectory, fontSize: c?.active?.currentFontSize)
            controllers.append(new)
            guard let w = new.window else { return }
            if let host { w.setFrame(host.frame, display: false); (host.tabGroup?.selectedWindow ?? host).addTabbedWindow(w, ordered: .above) }
            else if let o = c?.window { w.setFrameTopLeftPoint(NSPoint(x: o.frame.minX + 24, y: o.frame.maxY - 24)) }
            w.makeKeyAndOrderFront(nil)
            new.focus(new.active)
        } catch {
            let a = NSAlert(); a.messageText = "No se pudo abrir el terminal"; a.informativeText = "\(error)"; a.runModal()
        }
    }
    func reload(_ c: Config = Config.load()) {
        config = c
        buildMenus()
        controllers.flatMap(\.panes).forEach { $0.apply(c) }
        showErrors()
    }
    private func showErrors() {
        guard !config.errors.isEmpty, smokeDirectory == nil else { return }
        let a = NSAlert()
        a.messageText = "Hay errores en la configuración"
        a.informativeText = config.errors.prefix(12).joined(separator: "\n") + "\n\nEl resto de opciones se ha aplicado."
        if let w = current?.window { a.beginSheetModal(for: w) } else { a.runModal() }
    }
    private func openConfig() {
        let path = Config.defaultPath, fm = FileManager.default
        if !fm.fileExists(atPath: path) {
            do {
                try fm.createDirectory(atPath: (path as NSString).deletingLastPathComponent, withIntermediateDirectories: true)
                let template = Bundle.main.path(forResource: "config.example", ofType: nil).flatMap { try? String(contentsOfFile: $0, encoding: .utf8) }
                try (template ?? "# Configuración de antTerm\n").write(toFile: path, atomically: true, encoding: .utf8)
            } catch { NSAlert(error: error).runModal(); return }
        }
        NSWorkspace.shared.open([URL(fileURLWithPath: path)], withApplicationAt: URL(fileURLWithPath: "/System/Applications/TextEdit.app"), configuration: NSWorkspace.OpenConfiguration())
    }

    // MARK: Menús

    private static func item(_ title: String, _ action: String, _ c: Config) -> NSMenuItem {
        let i = NSMenuItem(title: title, action: #selector(menuAction(_:)), keyEquivalent: "")
        i.target = shared; i.representedObject = action
        // Atajo más corto asignado a la acción.
        let triggers = c.keybinds.filter { $0.value == action || ($0.value == action + ":1") }.keys
        if let t = triggers.min(by: { ($0.mods.count, $0.key == "=" ? 1 : 0, $0.key) < ($1.mods.count, $1.key == "=" ? 1 : 0, $1.key) }) {
            (i.keyEquivalent, i.keyEquivalentModifierMask) = Shortcuts.menuKey(t)
        }
        return i
    }
    @objc func menuAction(_ i: NSMenuItem) {
        guard let a = i.representedObject as? String else { return }
        // Si se está escribiendo en el campo de búsqueda, el portapapeles va al campo.
        if let editor = NSApp.keyWindow?.firstResponder as? NSText {
            switch a {
            case "copy_to_clipboard": editor.copy(nil); return
            case "paste_from_clipboard": editor.paste(nil); return
            case "select_all": editor.selectAll(nil); return
            default: break
            }
        }
        perform(a)
    }
    func validateMenuItem(_ i: NSMenuItem) -> Bool {
        guard let a = i.representedObject as? String else { return true }
        return current != nil || ["new_window", "new_tab", "quit", "open_config", "reload_config"].contains(a)
    }
    private static func menu(_ title: String, _ items: [(String, String)?], _ c: Config) -> NSMenu {
        let m = NSMenu(title: title)
        for i in items { m.addItem(i.map { item($0.0, $0.1, c) } ?? .separator()) }
        return m
    }
    /// `card`: acciones de la tarjeta sobre la que se abre.
    static func contextMenu(_ c: Config, card: [NSMenuItem] = []) -> NSMenu {
        let m = menu("", [("Copiar", "copy_to_clipboard"), ("Pegar", "paste_from_clipboard"), nil, ("Dividir a la derecha", "new_split:right"), ("Dividir abajo", "new_split:down"), nil,
                  ("Limpiar", "clear_screen"), ("Reiniciar terminal", "reset"), nil, ("Cerrar panel", "close_surface")], c)
        if !card.isEmpty { for (i, item) in ([.separator()] + card).enumerated() { m.insertItem(item, at: 2 + i) } }
        return m
    }
    private func buildMenus() {
        let c = config, main = NSMenu()
        func add(_ m: NSMenu) { let i = NSMenuItem(title: m.title, action: nil, keyEquivalent: ""); i.submenu = m; main.addItem(i) }
        let app = Self.menu("antTerm", [("Abrir configuración…", "open_config"), ("Recargar configuración", "reload_config"), nil], c)
        app.insertItem(NSMenuItem(title: "Acerca de antTerm", action: #selector(NSApplication.orderFrontStandardAboutPanel(_:)), keyEquivalent: ""), at: 0)
        app.insertItem(.separator(), at: 1)
        app.addItem(NSMenuItem(title: "Ocultar antTerm", action: #selector(NSApplication.hide(_:)), keyEquivalent: "h"))
        app.addItem(.separator()); app.addItem(Self.item("Salir de antTerm", "quit", c))
        add(app)
        add(Self.menu("Archivo", [("Nueva ventana", "new_window"), ("Nueva pestaña", "new_tab"), nil, ("Dividir a la derecha", "new_split:right"), ("Dividir abajo", "new_split:down"), nil,
                                  ("Cerrar panel", "close_surface"), ("Cerrar pestaña", "close_tab"), ("Cerrar ventana", "close_window")], c))
        let edit = Self.menu("Edición", [("Copiar", "copy_to_clipboard"), ("Pegar", "paste_from_clipboard"), ("Seleccionar todo", "select_all"), nil,
                                  ("Buscar…", "start_search"), ("Resultado siguiente", "navigate_search:next"), ("Resultado anterior", "navigate_search:previous")], c)
        // Para los campos de texto del panel Git; en el terminal quedan desactivados.
        for (i, (title, sel, key)) in [("Deshacer", "undo:", "z"), ("Cortar", "cut:", "x")].enumerated() {
            edit.insertItem(NSMenuItem(title: title, action: Selector((sel)), keyEquivalent: key), at: i)
        }
        add(edit)
        add(Self.menu("Visualización", [("Aumentar texto", "increase_font_size"), ("Reducir texto", "decrease_font_size"), ("Tamaño original", "reset_font_size"), nil,
                                        ("Ir al principio", "scroll_to_top"), ("Ir al final", "scroll_to_bottom"), ("Página anterior", "scroll_page_up"), ("Página siguiente", "scroll_page_down"), nil,
                                        ("Panel Git", "toggle_git_panel"), nil, ("Limpiar", "clear_screen"), ("Reiniciar terminal", "reset"), nil, ("Pantalla completa", "toggle_fullscreen")], c))
        add(Self.menu("Paneles", [("Panel siguiente", "goto_split:next"), ("Panel anterior", "goto_split:previous"), ("Panel izquierdo", "goto_split:left"), ("Panel derecho", "goto_split:right"),
                                  ("Panel superior", "goto_split:up"), ("Panel inferior", "goto_split:down"), nil, ("Igualar paneles", "equalize_splits"), ("Ampliar panel", "toggle_split_zoom")], c))
        let win = Self.menu("Ventana", [("Pestaña siguiente", "next_tab"), ("Pestaña anterior", "previous_tab"), nil], c)
        win.insertItem(NSMenuItem(title: "Minimizar", action: #selector(NSWindow.performMiniaturize(_:)), keyEquivalent: "m"), at: 0)
        add(win)
        NSApp.mainMenu = main; NSApp.windowsMenu = win
    }
}
