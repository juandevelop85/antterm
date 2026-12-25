import AntBridge
import Foundation

public struct CommandResult {
    public let status: Int32
    public let out: Data
    public let err: String
    public let timedOut: Bool
    /// Mensaje legible para mostrar al usuario.
    public let message: String

    public init(status: Int32, out: Data, err: String) { self.status = status; self.out = out; self.err = err; timedOut = false; message = err }
    init(_ r: inout Reader) {
        status = Int32(r.int()); out = Data(r.raw()); err = r.str(); timedOut = r.bool(); message = r.str()
    }
    public var ok: Bool { status == 0 && !timedOut }
    public var text: String { String(decoding: out, as: UTF8.self) }
    public var line: String { text.trimmingCharacters(in: .whitespacesAndNewlines) }
}

/// Llama a una operación de rust/ffi/src/git.rs: allí se leen los argumentos en este mismo orden.
func git(_ op: String, in repo: Repository? = nil, _ arguments: (inout Writer) -> Void = { _ in }) -> Reader {
    var w = Writer()
    w.str(op)
    if let r = repo { w.str(r.root); w.str(r.gitDir); w.str(r.commonDir); w.pairs(r.environment) }
    arguments(&w)
    return Reader(ant_git(w.data, w.data.count))
}

public enum Command {
    /// Busca un ejecutable en las ubicaciones habituales y en el PATH (una app gráfica no hereda el PATH del shell).
    public static func find(_ name: String) -> String? { var r = git("find") { $0.str(name) }; return r.text() }

    /// PATH del shell de inicio de sesión, para que los hooks encuentren node, python, etc.
    public static let loginPath: String = { var r = git("loginPath"); return r.str() }()

    /// Ejecuta sin shell (argumentos literales) y bloquea hasta terminar. No llamar en el hilo principal.
    public static func run(_ path: String, _ args: [String], in dir: String, env: [String: String] = [:],
                           input: String? = nil, timeout: Double = 15) -> CommandResult {
        var r = git("run") { $0.str(path); $0.strings(args); $0.str(dir); $0.pairs(env); $0.opt(input); $0.real(timeout) }
        return CommandResult(&r)
    }
}
