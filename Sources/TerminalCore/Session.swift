import AntBridge
import Foundation

public enum SessionError: Error, CustomStringConvertible {
    case spawn(Int32)
    public var description: String {
        switch self { case .spawn(let e): return "No se pudo crear el PTY: \(String(cString: strerror(e)))" }
    }
}

/// Un proceso en un PTY conectado a un `Terminal`. El motor lee y escribe en sus propios hilos.
public final class Session {
    public struct Options {
        public var command: [String]? = nil
        public var directory: String? = nil
        public var environment: [String: String] = [:]
        public var cols = 80, rows = 24, scrollback = 10_000
        /// Tarjetas de comandos. Solo sin `command` y si el shell es compatible.
        public var cards = false
        public init() {}
    }

    private let ptr: OpaquePointer
    private let terminal: Terminal
    public let pid: pid_t

    /// Se llaman desde el hilo lector.
    public var onOutput: (() -> Void)?
    public var onEvent: ((TerminalEvent) -> Void)?
    public var onExit: ((Int32) -> Void)?

    /// Una app gráfica no hereda el idioma del shell: se deduce del sistema.
    private static var language: [String: String] {
        let env = ProcessInfo.processInfo.environment
        guard ["LC_ALL", "LC_CTYPE", "LANG"].allSatisfy({ env[$0] == nil }) else { return [:] }
        let lang = "\(Locale.current.identifier.split(separator: "@")[0]).UTF-8"
        return ["LANG": access("/usr/share/locale/\(lang)", R_OK) == 0 ? lang : "en_US.UTF-8"]
    }

    public init(_ o: Options, configure: (Terminal) -> Void = { _ in }) throws {
        var w = Writer()
        w.bool(o.command != nil); if let c = o.command { w.strings(c) }
        w.opt(o.directory); w.pairs(Self.language.merging(o.environment) { $1 })
        w.int(o.cols); w.int(o.rows); w.int(o.scrollback); w.bool(o.cards)
        var error: Int32 = 0
        guard let p = ant_session_open(w.data, w.data.count, &error) else { throw SessionError.spawn(error) }
        ptr = p; pid = ant_session_pid(p)
        // La dirección del terminal no cambia mientras viva la sesión; solo se usa con el cerrojo.
        var t: OpaquePointer?
        let lock = ant_session_lock(p, &t)
        terminal = Terminal(borrowing: t!)
        configure(terminal)
        ant_session_unlock(lock)
    }
    deinit { ant_session_free(ptr) }

    /// Empieza a leer; llamar tras asignar los callbacks. El hilo lector retiene la sesión hasta que el proceso termina.
    public func start() {
        _ = ant_session_run(ptr, AntHandler(
            ctx: Unmanaged.passRetained(self).toOpaque(),
            output: { p in autoreleasepool { Unmanaged<Session>.fromOpaque(p).takeUnretainedValue().onOutput?() } },
            event: { p, kind, s, n in autoreleasepool { Unmanaged<Session>.fromOpaque(p).takeUnretainedValue().onEvent?(TerminalEvent(kind, s, n)) } },
            exit: { p, code in autoreleasepool { Unmanaged<Session>.fromOpaque(p).takeUnretainedValue().onExit?(code) } },
            release: { p in Unmanaged<Session>.fromOpaque(p).release() }))
    }

    @discardableResult
    public func withTerminal<T>(_ body: (Terminal) throws -> T) rethrows -> T {
        var t: OpaquePointer?
        let lock = ant_session_lock(ptr, &t); defer { ant_session_unlock(lock) }
        return try body(terminal)
    }

    public func write(_ b: [UInt8]) { ant_session_write(ptr, b, b.count) }
    public func write(_ s: String) { s.lend { ant_session_write(ptr, $0, $1) } }
    public func send(_ key: KeyInput) { write(withTerminal { $0.encode(key) }) }
    public func paste(_ text: String) { write(withTerminal { $0.encodePaste(text) }) }
    public func resize(cols: Int, rows: Int, cellPixels: (w: Int, h: Int)) { ant_session_resize(ptr, max(1, cols), max(1, rows), max(0, cellPixels.w), max(0, cellPixels.h)) }

    /// Hay un programa en primer plano distinto del shell.
    public var isBusy: Bool { ant_session_busy(ptr) }
    public var workingDirectory: String? { string(ant_session_directory(ptr)) }
    public var foregroundName: String? { string(ant_session_foreground(ptr)) }
    /// Cierra como lo haría una ventana de terminal: SIGHUP, y SIGKILL si se resiste.
    public func terminate() { ant_session_terminate(ptr) }
}
