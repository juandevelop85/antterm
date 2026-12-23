// swift-tools-version:6.0
import PackageDescription

let package = Package(
    name: "antTerm",
    platforms: [.macOS(.v14)],
    targets: [
        // fork/exec no es seguro desde Swift: vive en C.
        .target(name: "CPty"),
        // Emulador, PTY, codificación de teclado/ratón, configuración. Sin AppKit.
        .target(name: "TerminalCore", dependencies: ["CPty"]),
        // Repositorios Git mediante el `git` y el `gh` instalados. Sin interfaz.
        .target(name: "GitKit"),
        // Aplicación AppKit + Metal.
        .executableTarget(name: "antTerm", dependencies: ["TerminalCore", "GitKit"]),
        .testTarget(name: "TerminalCoreTests", dependencies: ["TerminalCore"]),
        .testTarget(name: "GitKitTests", dependencies: ["GitKit"]),
    ],
    swiftLanguageModes: [.v5]
)
