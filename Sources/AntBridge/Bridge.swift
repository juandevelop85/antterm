import Foundation
@_exported import CAnt

/// Recoge bytes creados en Rust y libera los originales. nil si no había valor.
package func bytes(_ b: AntBuf) -> [UInt8]? {
    guard let p = b.ptr else { return nil }
    defer { ant_buf_free(b) }
    return Array(UnsafeBufferPointer(start: p, count: b.len))
}
package func string(_ b: AntBuf) -> String? {
    guard let p = b.ptr else { return nil }
    defer { ant_buf_free(b) }
    return String(decoding: UnsafeBufferPointer(start: p, count: b.len), as: UTF8.self)
}
extension String {
    /// Presta el texto a una función de C como puntero y longitud.
    package func lend<T>(_ body: (UnsafePointer<UInt8>?, Int) -> T) -> T {
        var s = self
        return s.withUTF8 { body($0.baseAddress, $0.count) }
    }
}

/// Datos estructurados: campos seguidos, sin etiquetas. Pareja de rust/ffi/src/wire.rs.
package struct Writer {
    package private(set) var data: [UInt8] = []
    package init() {}
    package mutating func int(_ v: Int) { withUnsafeBytes(of: Int64(v).littleEndian) { data.append(contentsOf: $0) } }
    package mutating func real(_ v: Double) { withUnsafeBytes(of: v.bitPattern.littleEndian) { data.append(contentsOf: $0) } }
    package mutating func bool(_ v: Bool) { data.append(v ? 1 : 0) }
    package mutating func str(_ v: String) { int(v.utf8.count); data.append(contentsOf: v.utf8) }
    package mutating func opt(_ v: String?) { bool(v != nil); if let v { str(v) } }
    package mutating func list<C: Collection>(_ v: C, _ f: (inout Writer, C.Element) -> Void) { int(v.count); for x in v { f(&self, x) } }
    package mutating func strings<C: Collection>(_ v: C) where C.Element == String { list(v) { $0.str($1) } }
    package mutating func pairs(_ v: [String: String]) { list(v) { $0.str($1.key); $0.str($1.value) } }
}
package struct Reader {
    private let data: [UInt8]
    private var at = 0
    package init(_ b: AntBuf) { data = bytes(b) ?? [] }
    package mutating func raw() -> ArraySlice<UInt8> { let n = int(); defer { at += n }; return data[at..<(at + n)] }
    private mutating func word() -> UInt64 {
        defer { at += 8 }
        return data.withUnsafeBytes { UInt64(littleEndian: $0.loadUnaligned(fromByteOffset: at, as: UInt64.self)) }
    }
    package mutating func int() -> Int { Int(Int64(bitPattern: word())) }
    package mutating func real() -> Double { Double(bitPattern: word()) }
    package mutating func bool() -> Bool { defer { at += 1 }; return data[at] != 0 }
    package mutating func str() -> String { String(decoding: raw(), as: UTF8.self) }
    package mutating func opt<T>(_ f: (inout Reader) -> T) -> T? { bool() ? f(&self) : nil }
    package mutating func text() -> String? { opt { $0.str() } }
    package mutating func list<T>(_ f: (inout Reader) -> T) -> [T] {
        let n = int(); var out: [T] = []; out.reserveCapacity(n)
        for _ in 0..<n { out.append(f(&self)) }
        return out
    }
}
