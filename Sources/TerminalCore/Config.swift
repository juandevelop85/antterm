import Foundation

public struct KeyTrigger: Hashable {
    public var mods: Set<String>
    public var key: String

    /// "cmd+shift+d", "ctrl+tab", "cmd++"…
    public init?(_ text: String) {
        var s = text.lowercased().trimmingCharacters(in: .whitespaces)
        var key = ""
        if s == "+" || s.hasSuffix("++") { key = "+"; s = String(s.dropLast(s == "+" ? 1 : 2)) }
        var parts = s.split(separator: "+").map(String.init)
        if key.isEmpty { guard let k = parts.popLast() else { return nil }; key = k }
        let alias = ["super": "cmd", "command": "cmd", "opt": "alt", "option": "alt", "control": "ctrl"]
        mods = []
        for p in parts {
            let m = alias[p] ?? p
            guard ["cmd", "alt", "ctrl", "shift"].contains(m) else { return nil }
            mods.insert(m)
        }
        let keyAlias = ["arrow_up": "up", "arrow_down": "down", "arrow_left": "left", "arrow_right": "right", "return": "enter",
                        "esc": "escape", "plus": "+", "minus": "-", "equal": "=", "comma": ",", "page_up": "pageup", "page_down": "pagedown"]
        self.key = keyAlias[key] ?? key
        guard self.key.count == 1 || Self.named.contains(self.key) else { return nil }
    }
    public init(mods: Set<String>, key: String) { self.mods = mods; self.key = key }
    public static let named: Set<String> = Set(["up", "down", "left", "right", "enter", "tab", "escape", "backspace", "delete", "home", "end",
                                                "pageup", "pagedown", "insert", "space"] + (1...20).map { "f\($0)" })
}

public struct Theme: Equatable {
    public var colors = ColorScheme()
    public var selectionBackground: UInt32 = 0x444444
    public var selectionForeground: UInt32?
    public init() {}

    static func make(_ bg: UInt32, _ fg: UInt32, _ cursor: UInt32, _ sel: UInt32, _ ansi: [UInt32]) -> Theme {
        var t = Theme()
        t.colors.background = bg; t.colors.foreground = fg; t.colors.cursor = cursor; t.selectionBackground = sel
        t.colors.palette.replaceSubrange(0..<16, with: ansi)
        return t
    }
    /// Paletas propias del proyecto.
    public static let builtin: [String: Theme] = [
        "ant-dark": make(0x14171F, 0xD8DEE9, 0x8FB8FF, 0x33415C,
            [0x232834, 0xF07178, 0x9BD48A, 0xE9C46A, 0x7AA2F7, 0xC792EA, 0x6CCFD6, 0xC8D0DC,
             0x59637A, 0xFF8B92, 0xB5E8A5, 0xFFDC8A, 0x9BBBFF, 0xDDB0FA, 0x8FE6EC, 0xF2F5FA]),
        "ant-light": make(0xFAFAF7, 0x2B303B, 0x2F6FDE, 0xCFE0FF,
            [0x2B303B, 0xC2303B, 0x3B7D2A, 0x946800, 0x2F62C4, 0x8E3FB5, 0x167C85, 0x7A8290,
             0x5C6473, 0xD9434E, 0x4B9638, 0xAD7C0A, 0x3F78E0, 0xA655CE, 0x20939D, 0x9AA1AD]),
        "ant-contrast": make(0x000000, 0xFFFFFF, 0xFFFF00, 0x0050B0,
            [0x000000, 0xFF5555, 0x55FF55, 0xFFFF55, 0x6D9BFF, 0xFF77FF, 0x55FFFF, 0xDDDDDD,
             0x888888, 0xFF8888, 0x88FF88, 0xFFFF99, 0x99BBFF, 0xFFAAFF, 0x99FFFF, 0xFFFFFF]),
    ]
}

/// Configuración `clave = valor`, con nombres compatibles con Ghostty cuando el significado coincide.
public struct Config {
    public var fontFamily = "Menlo", fontSize = 13.0
    public var themeLight = "ant-dark", themeDark = "ant-dark"
    public var background: UInt32?, foreground: UInt32?, cursorColor: UInt32?
    public var selectionBackground: UInt32?, selectionForeground: UInt32?
    public var palette: [Int: UInt32] = [:]
    public var cursorStyle = CursorShape.block, cursorBlink = true
    public var paddingX = 8.0, paddingY = 6.0, cellHeightAdjust = 0.0
    public var backgroundOpacity = 1.0, unfocusedSplitOpacity = 0.75
    public var scrollbackLines = 10_000
    public var optionAsAlt = "false" // false | true | left | right
    public var copyOnSelect = false, confirmClose = true, pasteProtection = true, boldIsBright = false
    /// auto: aparece al entrar en un repositorio | hidden: solo con el atajo.
    public var gitPanel = "auto", gitPanelWidth = 360.0, gitPullRequests = true
    public var command: String?, workingDirectory: String?
    public var windowCols = 100, windowRows = 30
    public var keybinds: [KeyTrigger: String] = Config.defaultKeybinds
    public var errors: [String] = []
    public init() {}

    public static let actions: Set<String> = [
        "new_window", "new_tab", "close_surface", "close_window", "close_tab", "next_tab", "previous_tab", "last_tab", "goto_tab",
        "new_split", "goto_split", "resize_split", "equalize_splits", "toggle_split_zoom", "copy_to_clipboard", "paste_from_clipboard",
        "select_all", "increase_font_size", "decrease_font_size", "reset_font_size", "clear_screen", "reset", "scroll_to_top",
        "scroll_to_bottom", "scroll_page_up", "scroll_page_down", "start_search", "navigate_search", "toggle_fullscreen",
        "toggle_git_panel", "open_config", "reload_config", "text", "quit", "unbind"]

    public static let defaultKeybinds: [KeyTrigger: String] = {
        var d: [KeyTrigger: String] = [:]
        let list = """
        cmd+n=new_window|cmd+t=new_tab|cmd+w=close_surface|cmd+alt+w=close_tab|cmd+shift+w=close_window|cmd+q=quit
        ctrl+tab=next_tab|ctrl+shift+tab=previous_tab|cmd+shift+]=next_tab|cmd+shift+[=previous_tab|cmd+9=last_tab
        cmd+d=new_split:right|cmd+shift+d=new_split:down|cmd+]=goto_split:next|cmd+[=goto_split:previous
        cmd+alt+left=goto_split:left|cmd+alt+right=goto_split:right|cmd+alt+up=goto_split:up|cmd+alt+down=goto_split:down
        cmd+ctrl+left=resize_split:left,10|cmd+ctrl+right=resize_split:right,10|cmd+ctrl+up=resize_split:up,10|cmd+ctrl+down=resize_split:down,10
        cmd+ctrl+0=equalize_splits|cmd+shift+enter=toggle_split_zoom|cmd+enter=toggle_fullscreen|cmd+ctrl+f=toggle_fullscreen
        cmd+c=copy_to_clipboard|cmd+v=paste_from_clipboard|cmd+a=select_all|cmd+k=clear_screen
        cmd++=increase_font_size:1|cmd+-=decrease_font_size:1|cmd+0=reset_font_size
        cmd+home=scroll_to_top|cmd+end=scroll_to_bottom|cmd+pageup=scroll_page_up|cmd+pagedown=scroll_page_down
        cmd+f=start_search|cmd+g=navigate_search:next|cmd+shift+g=navigate_search:previous
        cmd+alt+g=toggle_git_panel
        cmd+,=open_config|cmd+shift+,=reload_config
        cmd+right=text:\\x05|cmd+left=text:\\x01|cmd+backspace=text:\\x15
        """
        for item in list.split(whereSeparator: { $0 == "|" || $0 == "\n" }) {
            guard let eq = splitBinding(String(item)), let t = KeyTrigger(eq.0) else { preconditionFailure("atajo inválido: \(item)") }
            d[t] = eq.1
        }
        d[KeyTrigger(mods: ["cmd"], key: "=")] = "increase_font_size:1"
        for i in 1...8 { d[KeyTrigger(mods: ["cmd"], key: "\(i)")] = "goto_tab:\(i)" }
        return d
    }()
    /// Separa `disparador=acción`; el disparador puede terminar en `=`.
    static func splitBinding(_ s: String) -> (String, String)? {
        guard s.count > 2, let i = s.dropFirst().firstIndex(of: "=") else { return nil }
        var j = i
        let n = s.index(after: i)
        if n < s.endIndex, s[n] == "=" { j = n }
        return (String(s[..<j]).trimmingCharacters(in: .whitespaces), String(s[s.index(after: j)...]).trimmingCharacters(in: .whitespaces))
    }

    public static var defaultPath: String {
        let env = ProcessInfo.processInfo.environment
        if let p = env["ANTTERM_CONFIG"], !p.isEmpty { return p }
        let base = env["XDG_CONFIG_HOME"].flatMap { $0.isEmpty ? nil : $0 } ?? NSHomeDirectory() + "/.config"
        return base + "/antterm/config"
    }
    public static func load(path: String = defaultPath) -> Config {
        guard FileManager.default.fileExists(atPath: path) else { return Config() }
        guard let s = try? String(contentsOfFile: path, encoding: .utf8) else {
            var c = Config(); c.errors = ["No se pudo leer \(path)"]; return c
        }
        return parse(s)
    }

    public static func parse(_ text: String) -> Config {
        var c = Config()
        let defaults = Config()
        for (n, raw) in text.components(separatedBy: .newlines).enumerated() {
            let line = raw.trimmingCharacters(in: .whitespaces)
            if line.isEmpty || line.hasPrefix("#") { continue }
            guard let eq = line.firstIndex(of: "=") else { c.errors.append("Línea \(n + 1): falta «=»"); continue }
            let key = line[..<eq].trimmingCharacters(in: .whitespaces)
            var v = line[line.index(after: eq)...].trimmingCharacters(in: .whitespaces)
            if v.count >= 2, v.hasPrefix("\""), v.hasSuffix("\"") { v = String(v.dropFirst().dropLast()) }
            if let e = c.set(String(key), v, defaults) { c.errors.append("Línea \(n + 1): \(e)") }
        }
        return c
    }

    private mutating func set(_ key: String, _ v: String, _ d: Config) -> String? {
        let bad = "valor no válido para \(key): \(v)"
        func number(_ path: WritableKeyPath<Config, Double>, _ r: ClosedRange<Double>) -> String? {
            if v.isEmpty { self[keyPath: path] = d[keyPath: path]; return nil }
            guard let x = Double(v), r.contains(x) else { return bad }
            self[keyPath: path] = x; return nil
        }
        func integer(_ path: WritableKeyPath<Config, Int>, _ r: ClosedRange<Int>) -> String? {
            if v.isEmpty { self[keyPath: path] = d[keyPath: path]; return nil }
            guard let x = Int(v), r.contains(x) else { return bad }
            self[keyPath: path] = x; return nil
        }
        func bool(_ path: WritableKeyPath<Config, Bool>) -> String? {
            if v.isEmpty { self[keyPath: path] = d[keyPath: path]; return nil }
            guard v == "true" || v == "false" else { return bad }
            self[keyPath: path] = v == "true"; return nil
        }
        func color(_ path: WritableKeyPath<Config, UInt32?>) -> String? {
            if v.isEmpty { self[keyPath: path] = nil; return nil }
            guard let x = parseColor(v) else { return bad }
            self[keyPath: path] = x; return nil
        }
        switch key {
        case "font-family": fontFamily = v.isEmpty ? d.fontFamily : v
        case "font-size": return number(\.fontSize, 4...200)
        case "theme":
            var light = v, dark = v
            if v.isEmpty { light = d.themeLight; dark = d.themeDark }
            if v.contains(":") {
                for p in v.split(separator: ",") {
                    let kv = p.split(separator: ":").map { $0.trimmingCharacters(in: .whitespaces) }
                    guard kv.count == 2 else { return bad }
                    if kv[0] == "light" { light = kv[1] } else if kv[0] == "dark" { dark = kv[1] } else { return bad }
                }
            }
            guard Theme.builtin[light] != nil, Theme.builtin[dark] != nil else {
                return "tema desconocido: \(v) (disponibles: \(Theme.builtin.keys.sorted().joined(separator: ", ")))"
            }
            themeLight = light; themeDark = dark
        case "background": return color(\.background)
        case "foreground": return color(\.foreground)
        case "cursor-color": return color(\.cursorColor)
        case "selection-background": return color(\.selectionBackground)
        case "selection-foreground": return color(\.selectionForeground)
        case "palette":
            if v.isEmpty { palette = [:]; return nil }
            let kv = v.split(separator: "=", maxSplits: 1).map { $0.trimmingCharacters(in: .whitespaces) }
            guard kv.count == 2, let i = Int(kv[0]), (0..<256).contains(i), let c = parseColor(kv[1]) else { return bad }
            palette[i] = c
        case "cursor-style":
            guard let s = v.isEmpty ? d.cursorStyle : CursorShape(rawValue: v) else { return bad }
            cursorStyle = s
        case "cursor-style-blink": return bool(\.cursorBlink)
        case "window-padding-x": return number(\.paddingX, 0...200)
        case "window-padding-y": return number(\.paddingY, 0...200)
        case "adjust-cell-height": return number(\.cellHeightAdjust, -10...50)
        case "background-opacity": return number(\.backgroundOpacity, 0...1)
        case "unfocused-split-opacity": return number(\.unfocusedSplitOpacity, 0.15...1)
        case "scrollback-limit-lines": return integer(\.scrollbackLines, 0...10_000_000)
        case "macos-option-as-alt":
            let x = v.isEmpty ? "false" : v
            guard ["true", "false", "left", "right"].contains(x) else { return bad }
            optionAsAlt = x
        case "copy-on-select": return bool(\.copyOnSelect)
        case "confirm-close-surface": return bool(\.confirmClose)
        case "clipboard-paste-protection": return bool(\.pasteProtection)
        case "bold-is-bright": return bool(\.boldIsBright)
        case "git-panel":
            let x = v.isEmpty ? "auto" : v
            guard ["auto", "hidden"].contains(x) else { return bad }
            gitPanel = x
        case "git-panel-width": return number(\.gitPanelWidth, 280...900)
        case "git-pull-requests": return bool(\.gitPullRequests)
        case "command": command = v.isEmpty ? nil : v
        case "working-directory": workingDirectory = v.isEmpty ? nil : (v as NSString).expandingTildeInPath
        case "window-width": return integer(\.windowCols, 10...1000)
        case "window-height": return integer(\.windowRows, 4...1000)
        case "keybind":
            if v.isEmpty { keybinds = d.keybinds; return nil }
            if v == "clear" { keybinds = [:]; return nil }
            guard let (t, action) = Self.splitBinding(v), let trigger = KeyTrigger(t) else { return "atajo no válido: \(v)" }
            guard Self.actions.contains(String(action.split(separator: ":")[0])) else { return "acción desconocida: \(action)" }
            keybinds[trigger] = action == "unbind" ? nil : action
        default: return "clave desconocida: \(key)"
        }
        return nil
    }

    public func theme(dark: Bool) -> Theme {
        var t = Theme.builtin[dark ? themeDark : themeLight] ?? Theme()
        if let c = background { t.colors.background = c }
        if let c = foreground { t.colors.foreground = c }
        if let c = cursorColor { t.colors.cursor = c }
        if let c = selectionBackground { t.selectionBackground = c }
        if let c = selectionForeground { t.selectionForeground = c }
        for (i, c) in palette { t.colors.palette[i] = c }
        return t
    }
    /// Interpreta \xNN, \n, \r, \t, \e y \\ en la acción text:.
    public static func unescape(_ s: String) -> String {
        var out = "", it = Array(s)[...]
        while let c = it.popFirst() {
            guard c == "\\", let e = it.popFirst() else { out.append(c); continue }
            switch e {
            case "n": out += "\n"
            case "r": out += "\r"
            case "t": out += "\t"
            case "e": out += "\u{1b}"
            case "x":
                if it.count >= 2, let v = UInt8(String(it.prefix(2)), radix: 16) { it.removeFirst(2); out.unicodeScalars.append(Unicode.Scalar(v)) }
            default: out.append(e)
            }
        }
        return out
    }
}
