import AntBridge

public struct KeyTrigger: Hashable {
    public var mods: Set<String>
    public var key: String

    public init(mods: Set<String>, key: String) { self.mods = mods; self.key = key }
    /// "cmd+shift+d", "ctrl+tab", "cmd++"…
    public init?(_ text: String) {
        var r = Reader(text.lend { ant_key_trigger($0, $1) })
        guard let k = r.opt({ KeyTrigger(&$0) }) else { return nil }
        self = k
    }
    init(_ r: inout Reader) {
        let m = KeyMods(rawValue: r.int())
        mods = Set([(KeyMods.shift, "shift"), (.alt, "alt"), (.ctrl, "ctrl"), (.cmd, "cmd")].filter { m.contains($0.0) }.map(\.1))
        key = r.str()
    }
}

public struct Theme: Equatable {
    public var colors: ColorScheme
    public var selectionBackground: UInt32
    public var selectionForeground: UInt32?
    /// En el orden de `TabColor.all`.
    public private(set) var tabColors: [UInt32]
    public func color(_ c: TabColor) -> UInt32 { tabColors[TabColor.all.firstIndex(of: c)!] }
    /// El tema por defecto.
    public init() { self = Self.standard }
    private static let standard = Config().theme(dark: true)
    init(_ r: inout Reader) {
        colors = ColorScheme(&r); selectionBackground = UInt32(r.int()); selectionForeground = r.opt { UInt32($0.int()) }
        tabColors = r.list { UInt32($0.int()) }
    }
}

/// Configuración `clave = valor`, ya interpretada por el motor.
public struct Config {
    public let fontFamily: String, fontSize: Double
    public let paddingX: Double, paddingY: Double, cellHeightAdjust: Double
    public let backgroundOpacity: Double, unfocusedSplitOpacity: Double
    /// auto: aparece al entrar en un repositorio | hidden: solo con el atajo.
    public let gitPanel: String, gitPanelWidth: Double, gitPullRequests: Bool
    /// Barra de pestañas: top | left | right. Cambia también desde el menú.
    public var tabPosition: String
    public let tabBarWidth: Double
    /// Tarjetas de comandos; con `false`, la vista clásica.
    public let commandCards: Bool
    public let cursorStyle: CursorShape, cursorBlink: Bool
    public let scrollbackLines: Int, windowCols: Int, windowRows: Int
    public let copyOnSelect: Bool, confirmClose: Bool, pasteProtection: Bool, boldIsBright: Bool
    /// false | true | left | right
    public let optionAsAlt: String
    public let command: String?, workingDirectory: String?
    public let keybinds: [KeyTrigger: String]
    public let errors: [String]
    private let light: Theme, dark: Theme

    /// Valores por defecto.
    public init() { self = Self.standard }
    private static let standard = parse("")
    /// Mismo orden que `write_config` en rust/ffi/src/lib.rs.
    private init(_ b: AntBuf) {
        var r = Reader(b)
        fontFamily = r.str()
        fontSize = r.real(); paddingX = r.real(); paddingY = r.real(); cellHeightAdjust = r.real()
        backgroundOpacity = r.real(); unfocusedSplitOpacity = r.real(); gitPanelWidth = r.real(); tabBarWidth = r.real()
        cursorStyle = CursorShape(r.int()); scrollbackLines = r.int(); windowCols = r.int(); windowRows = r.int()
        cursorBlink = r.bool(); copyOnSelect = r.bool(); confirmClose = r.bool()
        pasteProtection = r.bool(); boldIsBright = r.bool(); gitPullRequests = r.bool(); commandCards = r.bool()
        optionAsAlt = r.str(); gitPanel = r.str(); tabPosition = r.str(); command = r.text(); workingDirectory = r.text()
        keybinds = Dictionary(r.list { (KeyTrigger(&$0), $0.str()) }) { $1 }
        errors = r.list { $0.str() }
        light = Theme(&r); dark = Theme(&r)
    }
    public static func load() -> Config { Config(ant_config_load()) }
    public static func parse(_ text: String) -> Config { Config(text.lend { ant_config_parse($0, $1) }) }
    /// Cambia una sola clave del archivo; si no existe, parte de `template`. Devuelve el error, si lo hay.
    public static func save(_ key: String, _ value: String, template: String, to path: String = defaultPath) -> String? {
        var w = Writer()
        for s in [key, value, template, path] { w.str(s) }
        return string(w.data.withUnsafeBufferPointer { ant_config_save($0.baseAddress, $0.count) })
    }
    public func theme(dark isDark: Bool) -> Theme { isDark ? dark : light }

    public static var defaultPath: String { string(ant_config_path())! }
    /// Interpreta \xNN, \n, \r, \t, \e y \\ en la acción text:.
    public static func unescape(_ s: String) -> String { string(s.lend { ant_config_unescape($0, $1) })! }
}
