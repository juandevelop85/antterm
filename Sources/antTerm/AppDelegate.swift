import AppKit
import TerminalCore

final class AppDelegate: NSObject, NSApplicationDelegate, NSMenuItemValidation {
    static let shared = AppDelegate()
    private(set) var windows: [TerminalWindowController] = []
    var tabs: [TerminalTab] { windows.flatMap(\.tabs) }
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
        NSWindow.allowsAutomaticWindowTabbing = false // las pestañas son propias
        config = Config.load()
        buildMenus()
        appearance = NSApp.observe(\.effectiveAppearance) { [weak self] _, _ in
            DispatchQueue.main.async { self?.tabs.flatMap(\.panes).forEach { $0.appearanceChanged() } }
        }
        if let dir = smokeDirectory { SmokeTest(dir).run(); return }
        loadPinned()
        perform("new_window")
        NSApp.activate()
        showErrors()
    }
    func applicationShouldTerminateAfterLastWindowClosed(_ a: NSApplication) -> Bool { false }
    func applicationShouldHandleReopen(_ a: NSApplication, hasVisibleWindows v: Bool) -> Bool { if !v { perform("new_window") }; return true }
    func applicationSupportsSecureRestorableState(_ a: NSApplication) -> Bool { true }
    func applicationShouldTerminate(_ a: NSApplication) -> NSApplication.TerminateReply {
        let busy = windows.flatMap(\.busyPanes)
        if smokeDirectory == nil, config.confirmClose, !busy.isEmpty {
            let al = NSAlert()
            al.messageText = "¿Salir de antTerm?"
            al.informativeText = "Hay \(busy.count) proceso(s) en ejecución que se terminarán."
            al.addButton(withTitle: "Salir"); al.addButton(withTitle: "Cancelar")
            if al.runModal() != .alertFirstButtonReturn { return .terminateCancel }
        }
        tabsChanged(); quitting = true // al terminar sus shells, las fijadas no se olvidan
        tabs.flatMap(\.panes).forEach { $0.shutdown() }
        return .terminateNow
    }

    var current: TerminalWindowController? {
        (NSApp.keyWindow ?? NSApp.mainWindow)?.windowController as? TerminalWindowController ?? windows.last
    }

    // MARK: Pestañas fijadas

    /// Las que no están en ninguna ventana: al arrancar, todas; después, las de ventanas cerradas.
    private(set) var parked: [SavedTab] = []
    private var stored: [SavedTab] = [], quitting = false, warned = false
    func loadPinned() { parked = Tabs.load(); stored = parked }
    /// Guarda las fijadas si algo cambió.
    func tabsChanged() {
        let now = parked + tabs.filter(\.pinned).map(\.saved)
        guard !quitting, now != stored else { return }
        stored = now
        if let e = Tabs.save(now), !warned { warned = true; alert("No se pudieron guardar las pestañas fijadas", e) }
    }
    func park(_ s: SavedTab) { parked.append(s) }
    /// Para las pruebas.
    func unpark(_ name: String) { parked.removeAll { $0.name == name }; tabsChanged() }
    func closing(_ c: TerminalWindowController) {
        guard !quitting else { return }
        parked += c.tabs.filter(\.pinned).map(\.saved)
        windows.removeAll { $0 === c }
        tabsChanged()
    }
    /// Abre las que esperaban ventana; las que fallen siguen guardadas.
    private func restorePinned() -> [TerminalTab] {
        var open: [TerminalTab] = [], failed: [SavedTab] = [], reason = ""
        for s in parked {
            var isDir: ObjCBool = false
            let dir = s.directory.flatMap { FileManager.default.fileExists(atPath: $0, isDirectory: &isDir) && isDir.boolValue ? $0 : nil }
            do {
                let t = try TerminalTab(config: config, directory: dir)
                t.name = s.name; t.color = s.color; t.pinned = true
                if dir == nil { t.missing = s.directory }
                open.append(t)
            } catch { failed.append(s); reason = "\(error)" }
        }
        parked = failed
        if !failed.isEmpty { DispatchQueue.main.async { self.alert("No se pudieron abrir \(failed.count) pestañas fijadas", reason + "\nSiguen guardadas para la próxima vez.") } }
        return open
    }
    private func alert(_ title: String, _ text: String) {
        guard smokeDirectory == nil else { print("AVISO: \(title): \(text)"); return }
        let a = NSAlert(); a.messageText = title; a.informativeText = text
        if let w = current?.window { a.beginSheetModal(for: w) } else { a.runModal() }
    }

    // MARK: Acciones

    func perform(_ action: String, from source: TerminalTab? = nil) {
        let c = source?.owner ?? current, t = source ?? c?.current
        switch action {
        case "new_window": openWindow(from: t)
        case "new_tab": if let c { newTab(in: c, from: t) } else { openWindow(from: nil) }
        case "quit": NSApp.terminate(nil)
        case "open_config": openConfig()
        case "reload_config": reload()
        case let a where a.hasPrefix("tab_position:"): setTabPosition(String(a.dropFirst(13)))
        default: if let c, let t { c.perform(action, in: t) }
        }
    }
    private func makeTab(like t: TerminalTab?) -> TerminalTab? {
        do { return try TerminalTab(config: config, directory: t?.active?.session.workingDirectory, fontSize: t?.active?.currentFontSize) } catch {
            alert("No se pudo abrir el terminal", "\(error)"); return nil
        }
    }
    private func newTab(in c: TerminalWindowController, from t: TerminalTab?) { if let n = makeTab(like: t) { c.insert(n) } }
    private func openWindow(from t: TerminalTab?) {
        let restored = windows.isEmpty ? restorePinned() : []
        let all = restored + [makeTab(like: t)].compactMap { $0 }
        guard !all.isEmpty else { return }
        let c = TerminalWindowController(tabs: all, config: config)
        windows.append(c)
        if let o = t?.window { c.window?.setFrameTopLeftPoint(NSPoint(x: o.frame.minX + 24, y: o.frame.maxY - 24)) }
        c.window?.makeKeyAndOrderFront(nil)
        c.current.focus(c.current.active)
    }
    /// Cambia la barra al momento y lo guarda en la configuración, sin tocar el resto.
    private func setTabPosition(_ p: String) {
        guard TabPosition(rawValue: p) != nil else { return }
        let old = config
        config.tabPosition = p
        windows.forEach { $0.apply(config, old: old) }
        if let e = Config.save("tab-position", p, template: Self.template) { alert("No se pudo guardar la posición", e + "\nSe aplica solo en esta sesión.") }
    }
    private static var template: String { Bundle.main.path(forResource: "config.example", ofType: nil).flatMap { try? String(contentsOfFile: $0, encoding: .utf8) } ?? "# Configuración de antTerm\n" }
    func reload(_ c: Config = Config.load()) {
        let old = config
        config = c
        buildMenus()
        windows.forEach { $0.apply(c, old: old) }
        tabs.flatMap(\.panes).forEach { $0.apply(c) }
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
                try Self.template.write(toFile: path, atomically: true, encoding: .utf8)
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
        if let t = current?.current {
            if a == "toggle_tab_pin" { i.title = t.pinned ? "Soltar pestaña" : "Fijar pestaña" }
            if a.hasPrefix("tab_color:") { i.state = a == "tab_color:" + (t.color?.id ?? "none") ? .on : .off }
        }
        if a.hasPrefix("tab_position:") { i.state = a == "tab_position:" + config.tabPosition ? .on : .off; return true }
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
        func nest(_ m: NSMenu, in parent: NSMenu, at i: Int) { let x = NSMenuItem(title: m.title, action: nil, keyEquivalent: ""); x.submenu = m; parent.insertItem(x, at: i) }
        let view = main.item(withTitle: "Visualización")!.submenu!
        nest(Self.menu("Pestañas", [("Arriba", "tab_position:top"), ("A la izquierda", "tab_position:left"), ("A la derecha", "tab_position:right")], c), in: view, at: view.indexOfItem(withTitle: "Panel Git") + 1)
        let win = Self.menu("Ventana", [("Pestaña siguiente", "next_tab"), ("Pestaña anterior", "previous_tab"), nil, ("Renombrar pestaña…", "rename_tab"), ("Fijar pestaña", "toggle_tab_pin"), nil], c)
        nest(Self.menu("Color de la pestaña", TabColor.all.map { ($0.label, "tab_color:" + $0.id) } + [nil, ("Ninguno", "tab_color:none")], c), in: win, at: 4)
        win.insertItem(NSMenuItem(title: "Minimizar", action: #selector(NSWindow.performMiniaturize(_:)), keyEquivalent: "m"), at: 0)
        add(win)
        NSApp.mainMenu = main; NSApp.windowsMenu = win
    }
}
