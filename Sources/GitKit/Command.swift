import Foundation

public struct CommandResult {
    public var status: Int32
    public var out: Data
    public var err: String
    public var timedOut = false
    public init(status: Int32, out: Data, err: String, timedOut: Bool = false) {
        self.status = status; self.out = out; self.err = err; self.timedOut = timedOut
    }
    public var ok: Bool { status == 0 && !timedOut }
    public var text: String { String(decoding: out, as: UTF8.self) }
    public var line: String { text.trimmingCharacters(in: .whitespacesAndNewlines) }
    /// Mensaje legible para mostrar al usuario.
    public var message: String {
        if timedOut { return "La operación tardó demasiado y se canceló." }
        let e = err.components(separatedBy: "\n").filter { !$0.hasPrefix("hint:") }.joined(separator: "\n").trimmingCharacters(in: .whitespacesAndNewlines)
        let m = e.isEmpty ? line : e
        return m.isEmpty ? "El comando terminó con código \(status)." : m
    }
}

public enum Command {
    /// Busca un ejecutable: PATH dado y ubicaciones habituales (una app gráfica no hereda el PATH del shell).
    public static func find(_ name: String) -> String? {
        ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"].map { "\($0)/\(name)" }.first { access($0, X_OK) == 0 }
    }

    /// PATH del shell de inicio de sesión, para que los hooks encuentren node, python, etc.
    public static let loginPath: String = {
        let fallback = "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"
        let shell = getpwuid(getuid()).flatMap { $0.pointee.pw_shell.map { String(cString: $0) } } ?? "/bin/zsh"
        let r = run(shell, ["-ilc", "printf '\\n__ANTS__%s\\n' \"$PATH\""], in: NSHomeDirectory(), timeout: 4)
        let found = r.text.components(separatedBy: "\n").last { $0.hasPrefix("__ANTS__") }.map { String($0.dropFirst(8)) }
        return found.flatMap { $0.contains("/") ? $0 + ":" + fallback : nil } ?? fallback
    }()

    /// Ejecuta sin shell (argumentos literales) y bloquea hasta terminar. No llamar en el hilo principal.
    public static func run(_ path: String, _ args: [String], in dir: String, env: [String: String] = [:],
                           input: Data? = nil, timeout: Double = 15) -> CommandResult {
        let p = Process()
        p.executableURL = URL(fileURLWithPath: path); p.arguments = args
        p.currentDirectoryURL = URL(fileURLWithPath: dir)
        p.environment = ProcessInfo.processInfo.environment.merging(env) { $1 }
        let out = Pipe(), err = Pipe(), done = DispatchSemaphore(value: 0), readers = DispatchGroup()
        p.standardOutput = out; p.standardError = err
        let inPipe = input.map { _ in Pipe() }
        p.standardInput = inPipe ?? FileHandle.nullDevice
        p.terminationHandler = { _ in done.signal() }

        final class Box { var data = Data(); let lock = NSLock() }
        let boxes = [Box(), Box()]
        do { try p.run() } catch { return CommandResult(status: 127, out: Data(), err: error.localizedDescription) }
        for (pipe, box) in zip([out, err], boxes) {
            readers.enter()
            DispatchQueue.global(qos: .userInitiated).async {
                while true {
                    let d = pipe.fileHandleForReading.availableData
                    if d.isEmpty { break }
                    box.lock.lock(); box.data.append(d); box.lock.unlock()
                }
                readers.leave()
            }
        }
        if let input, let h = inPipe?.fileHandleForWriting {
            _ = fcntl(h.fileDescriptor, F_SETNOSIGPIPE, 1)
            DispatchQueue.global().async { try? h.write(contentsOf: input); try? h.close() }
        }
        var timedOut = false
        if done.wait(timeout: .now() + timeout) == .timedOut {
            timedOut = true
            p.terminate()
            if done.wait(timeout: .now() + 2) == .timedOut { kill(p.processIdentifier, SIGKILL); done.wait() }
        }
        // Un nieto en segundo plano (p. ej. ssh ControlPersist) puede retener la tubería.
        _ = readers.wait(timeout: .now() + 1)
        func take(_ b: Box) -> Data { b.lock.lock(); defer { b.lock.unlock() }; return b.data }
        return CommandResult(status: p.terminationStatus, out: take(boxes[0]), err: String(decoding: take(boxes[1]), as: UTF8.self), timedOut: timedOut)
    }
}
