// Propiedades emoji para el motor en Rust: swift Tools/gen_emoji.swift >> rust/core/src/unicode_tables.rs
func table(_ name: String, _ test: (Unicode.Scalar.Properties) -> Bool) {
    var out: [(UInt32, UInt32)] = []
    for c in UInt32(0)..<0x110000 {
        guard let s = Unicode.Scalar(c), test(s.properties) else { continue }
        if let l = out.last, l.1 + 1 == c { out[out.count - 1].1 = c } else { out.append((c, c)) }
    }
    print("#[rustfmt::skip]\npub const \(name): &[(u32, u32)] = &[")
    for i in stride(from: 0, to: out.count, by: 6) { print("    " + out[i..<min(i + 6, out.count)].map { "(0x\(String($0.0, radix: 16)), 0x\(String($0.1, radix: 16)))" }.joined(separator: ", ") + ",") }
    print("];")
}
table("EMOJI") { $0.isEmoji }
table("EMOJI_MODIFIER_BASE") { $0.isEmojiModifierBase }
