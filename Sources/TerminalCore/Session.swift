import CPty
import Foundation

public enum SessionError: Error, CustomStringConvertible {
    case spawn(Int32)
    public var description: String {
        switch self { case .spawn(let e): return "No se pudo crear el PTY: \(String(cString: strerror(e)))" }
    }
}

/// Un proceso en un PTY conectado a un `Terminal`. Lee en su propio hilo.
public final class Session {
    public struct Options {
        public var command: [String]? = nil
        public var directory: String? = nil
        public var environment: [String: String] = [:]
        public var cols = 80, rows = 24, scrollback = 10_000
        public init() {}
    }

    private let terminal: Terminal
    private var mutex = UnsafeMutablePointer<pthread_mutex_t>.allocate(capacity: 1)
    private let writer = DispatchQueue(label: "antterm.pty.write")
    private let fd: Int32
    public let pid: pid_t
    private let stateLock = NSLock()
    private var closed = false
    private var reaped = false

    /// Se llaman desde el hilo lector.
    public var onOutput: (() -> Void)?
    public var onEvent: ((TerminalEvent) -> Void)?
    public var onExit: ((Int32) -> Void)?

    public static var loginShell: String {
        if let pw = getpwuid(getuid()), let s = pw.pointee.pw_shell {
            let shell = String(cString: s)
            if access(shell, X_OK) == 0 { return shell }
        }
        return "/bin/zsh"
    }

    public static func childEnvironment(_ base: [String: String] = ProcessInfo.processInfo.environment) -> [String: String] {
        var env = base
        for k in ["TERM_SESSION_ID", "COLUMNS", "LINES", "TERMCAP", "ITERM_SESSION_ID", "TERMINFO", "SHLVL", "NO_COLOR",
                  "__CFBundleIdentifier", "GHOSTTY_RESOURCES_DIR", "GHOSTTY_BIN_DIR", "GHOSTTY_SHELL_FEATURES"] { env[k] = nil }
        env["TERM"] = "xterm-256color"
        env["COLORTERM"] = "truecolor"
        env["TERM_PROGRAM"] = "antTerm"
        env["TERM_PROGRAM_VERSION"] = antVersion
        env["SHELL"] = loginShell
        if env["LC_ALL"] == nil && env["LC_CTYPE"] == nil && env["LANG"] == nil {
            let id = Locale.current.identifier.split(separator: "@")[0]
            let lang = "\(id).UTF-8"
            env["LANG"] = access("/usr/share/locale/\(lang)", R_OK) == 0 ? lang : "en_US.UTF-8"
        }
        return env
    }

    public init(_ o: Options, configure: (Terminal) -> Void = { _ in }) throws {
        terminal = Terminal(cols: o.cols, rows: o.rows, scrollback: o.scrollback)
        configure(terminal)

        // Sin comando: shell de inicio de sesión (argv[0] con guion).
        let shell = Self.loginShell
        let path = o.command?.first ?? shell
        let args = o.command ?? ["-" + (shell as NSString).lastPathComponent]
        let env = Self.childEnvironment().merging(o.environment) { $1 }.map { "\($0)=\($1)" }
        var argv: [UnsafeMutablePointer<CChar>?] = args.map { strdup($0) } + [nil]
        var envp: [UnsafeMutablePointer<CChar>?] = env.map { strdup($0) } + [nil]
        defer { argv.forEach { free($0) }; envp.forEach { free($0) } }
        var master: Int32 = -1
        let cell = terminal.cellPixelSize
        let dir = o.directory ?? NSHomeDirectory()
        let child = ant_pty_spawn(path, &argv, &envp, dir, UInt16(o.rows), UInt16(o.cols),
                                   UInt16(clamping: o.cols * cell.w), UInt16(clamping: o.rows * cell.h), &master)
        guard child > 0 else { throw SessionError.spawn(errno) }
        pid = child; fd = master

        // Reparto justo: la interfaz no espera indefinidamente durante una avalancha de salida.
        var attr = pthread_mutexattr_t()
        pthread_mutexattr_init(&attr)
        pthread_mutexattr_setpolicy_np(&attr, PTHREAD_MUTEX_POLICY_FAIRSHARE_NP)
        pthread_mutex_init(mutex, &attr)
        pthread_mutexattr_destroy(&attr)
    }
    deinit {
        pthread_mutex_destroy(mutex); mutex.deallocate()
    }

    /// Empieza a leer; llamar tras asignar los callbacks.
    public func start() {
        let t = Thread { [self] in readLoop() }
        t.name = "antterm.pty.read"; t.qualityOfService = .userInteractive; t.stackSize = 1 << 20
        t.start()
    }

    @discardableResult
    public func withTerminal<T>(_ body: (Terminal) throws -> T) rethrows -> T {
        pthread_mutex_lock(mutex); defer { pthread_mutex_unlock(mutex) }
        return try body(terminal)
    }

    private func readLoop() {
        let size = 1 << 16
        let buf = UnsafeMutablePointer<UInt8>.allocate(capacity: size)
        defer { buf.deallocate() }
        while true {
            let n = read(fd, buf, size)
            if n < 0 && errno == EINTR { continue }
            if n <= 0 { break }
            let (events, responses) = withTerminal { t -> ([TerminalEvent], [UInt8]) in
                t.feed(UnsafeBufferPointer(start: buf, count: n))
                return (t.takeEvents(), t.takeResponses())
            }
            if !responses.isEmpty { write(responses) }
            for e in events { onEvent?(e) }
            onOutput?()
        }
        var status: Int32 = 0
        while waitpid(pid, &status, 0) < 0 && errno == EINTR {}
        stateLock.lock(); closed = true; reaped = true; stateLock.unlock()
        writer.async { [fd] in Darwin.close(fd) }
        onExit?(ant_exit_code(status))
    }

    public func write(_ bytes: [UInt8]) {
        guard !bytes.isEmpty else { return }
        writer.async { [self] in
            stateLock.lock(); let dead = closed; stateLock.unlock()
            if dead { return }
            bytes.withUnsafeBufferPointer { b in
                var off = 0
                while off < b.count {
                    let n = Darwin.write(fd, b.baseAddress! + off, b.count - off)
                    if n < 0 { if errno == EINTR { continue }; return }
                    off += n
                }
            }
        }
    }
    public func write(_ s: String) { write(Array(s.utf8)) }

    public func send(_ key: KeyInput) { write(withTerminal { $0.encode(key) }) }
    public func paste(_ text: String) { write(withTerminal { $0.encodePaste(text) }) }

    public func resize(cols: Int, rows: Int, cellPixels: (w: Int, h: Int)) {
        let out = withTerminal { t -> [UInt8] in
            t.cellPixelSize = cellPixels
            t.resize(cols: cols, rows: rows)
            return t.takeResponses()
        }
        stateLock.lock()
        if !closed {
            _ = ant_pty_resize(fd, UInt16(clamping: rows), UInt16(clamping: cols),
                                UInt16(clamping: cols * cellPixels.w), UInt16(clamping: rows * cellPixels.h))
        }
        stateLock.unlock()
        write(out)
    }

    /// Hay un programa en primer plano distinto del shell.
    public var isBusy: Bool {
        stateLock.lock(); defer { stateLock.unlock() }
        if closed { return false }
        let fg = ant_pty_foreground(fd)
        return fg > 0 && fg != pid
    }
    public var workingDirectory: String? {
        stateLock.lock(); defer { stateLock.unlock() }
        if reaped { return nil }
        var buf = [CChar](repeating: 0, count: 1025)
        return ant_process_cwd(pid, &buf, buf.count) == 0 ? String(cString: buf) : nil
    }
    public var foregroundName: String? {
        stateLock.lock(); defer { stateLock.unlock() }
        if closed { return nil }
        let fg = ant_pty_foreground(fd)
        var buf = [CChar](repeating: 0, count: 256)
        return fg > 0 && ant_process_name(fg, &buf, buf.count) == 0 ? String(cString: buf) : nil
    }

    /// Cierra como lo haría una ventana de terminal: SIGHUP, y SIGKILL si se resiste.
    public func terminate() {
        signalChild(SIGHUP)
        DispatchQueue.global().asyncAfter(deadline: .now() + 2) { [self] in signalChild(SIGKILL) }
    }
    private func signalChild(_ sig: Int32) {
        stateLock.lock(); defer { stateLock.unlock() }
        guard !reaped else { return }
        let fg = ant_pty_foreground(fd)
        if fg > 0 && fg != pid { killpg(fg, sig) }
        killpg(pid, sig)
    }
}
