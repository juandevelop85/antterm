import AntBridge

/// Uno de los ocho colores de pestaña; el tono lo pone el tema.
public struct TabColor: Hashable {
    public let id: String, label: String
    public static let all: [TabColor] = {
        var r = Reader(ant_tab_colors())
        return r.list { TabColor(id: $0.str(), label: $0.str()) }
    }()
    private init(id: String, label: String) { self.id = id; self.label = label }
    public init?(_ id: String) {
        guard let c = Self.all.first(where: { $0.id == id }) else { return nil }
        self = c
    }
}

/// Lo que se recuerda de una pestaña fijada.
public struct SavedTab: Equatable {
    public var name: String?, color: TabColor?, directory: String?
    public init(name: String?, color: TabColor?, directory: String?) { self.name = name; self.color = color; self.directory = directory }
}

public enum Tabs {
    /// Dónde queda la pestaña `from` al llevarla a `to`; las fijadas van siempre primero.
    public static func place(_ pinned: [Bool], from: Int, to: Int) -> Int {
        let p = pinned.map { UInt8($0 ? 1 : 0) }
        return ant_tab_place(p, p.count, max(0, from), max(0, to))
    }
    /// nil: queda vacío y vale el título automático.
    public static func cleanName(_ s: String) -> String? { string(s.lend { ant_tab_name($0, $1) }) }
    /// Falso mientras el shell siga donde cayó por no existir su carpeta.
    public static func moved(_ now: String, configured: String?) -> Bool {
        now.lend { p, n in (configured ?? "").lend { ant_tab_moved(p, n, $0, $1) } }
    }
    public static func load() -> [SavedTab] {
        var r = Reader(ant_tabs_load())
        return r.list { SavedTab(name: $0.text(), color: $0.text().flatMap { TabColor($0) }, directory: $0.text()) }
    }
    /// Devuelve el error, si lo hay.
    public static func save(_ tabs: [SavedTab]) -> String? {
        var w = Writer()
        w.list(tabs) { $0.opt($1.name); $0.opt($1.color?.id); $0.opt($1.directory) }
        return string(w.data.withUnsafeBufferPointer { ant_tabs_save($0.baseAddress, $0.count) })
    }
}
