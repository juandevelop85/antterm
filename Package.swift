// swift-tools-version:6.0
import PackageDescription

// El motor (emulador, PTY, configuración y Git) está en Rust y lo comparte la versión de Linux.
// Tools/build.sh y Tools/test.sh lo compilan antes de llamar a SwiftPM.
let engine = "\(Context.packageDirectory)/.build/rust/release/libantterm_ffi.a"

let package = Package(
    name: "antTerm",
    platforms: [.macOS(.v14)],
    targets: [
        // Cabecera C del motor (rust/ffi).
        .systemLibrary(name: "CAnt"),
        // Paso de datos entre Swift y Rust.
        .target(name: "AntBridge", dependencies: ["CAnt"], linkerSettings: [.unsafeFlags([engine])]),
        // Terminal, sesiones y configuración con tipos de Swift. Sin AppKit.
        .target(name: "TerminalCore", dependencies: ["AntBridge"]),
        // Repositorios Git con tipos de Swift. Sin interfaz.
        .target(name: "GitKit", dependencies: ["AntBridge"]),
        // Aplicación AppKit + Metal.
        .executableTarget(name: "antTerm", dependencies: ["TerminalCore", "GitKit"]),
        .testTarget(name: "TerminalCoreTests", dependencies: ["TerminalCore"]),
        .testTarget(name: "GitKitTests", dependencies: ["GitKit"]),
    ],
    swiftLanguageModes: [.v5]
)
