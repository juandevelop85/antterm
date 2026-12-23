import AppKit
import CoreText
import Metal

struct Glyph {
    var x: Float = 0, y: Float = 0, w: Float = 0, h: Float = 0 // rectángulo en el atlas
    var isColor = false
    var isEmpty: Bool { w == 0 }
}

/// Fuente a un tamaño concreto con su atlas de glifos. Se comparte entre paneles. Solo hilo principal.
final class FontSet {
    let cellW: Int, cellH: Int, pad: Int
    let underlineY: Int, strikeY: Int, line: Int
    private let baseline: Int // desde abajo
    private let fonts: [CTFont]
    private let device: MTLDevice
    private(set) var texture: MTLTexture
    /// Cambia cuando el atlas se vacía: las coordenadas anteriores dejan de valer.
    private(set) var generation = 0
    private var cache: [UInt64: Glyph] = [:]
    private var ascii = [Glyph?](repeating: nil, count: 128 * 4)
    private var penX = 0, penY = 0
    private static let size = 2048

    private struct Key: Hashable { let family: String; let size: Double; let scale: CGFloat; let adjust: Double }
    private static var shared: [Key: FontSet] = [:]
    static func get(family: String, size: Double, scale: CGFloat, adjust: Double, device: MTLDevice) -> FontSet {
        let k = Key(family: family, size: size, scale: scale, adjust: adjust)
        if let f = shared[k] { return f }
        if shared.count > 8 { shared.removeAll() } // las vistas conservan la suya
        let f = FontSet(family: family, px: size * scale, adjust: Int((adjust * scale).rounded()), device: device)
        shared[k] = f
        return f
    }

    static func exists(_ family: String) -> Bool {
        let f = CTFontCreateWithName(family as CFString, 12, nil)
        let names = [CTFontCopyFamilyName(f), CTFontCopyPostScriptName(f), CTFontCopyFullName(f)].map { ($0 as String).lowercased() }
        return names.contains(family.lowercased())
    }

    private init(family: String, px: CGFloat, adjust: Int, device: MTLDevice) {
        self.device = device
        let base = FontSet.exists(family) ? CTFontCreateWithName(family as CFString, px, nil)
            : NSFont.monospacedSystemFont(ofSize: px, weight: .regular) as CTFont
        func trait(_ t: CTFontSymbolicTraits) -> CTFont { CTFontCreateCopyWithSymbolicTraits(base, px, nil, t, t) ?? base }
        fonts = [base, trait(.traitBold), trait(.traitItalic), trait([.traitBold, .traitItalic])]
        var ch: UniChar = 0x4D, g: CGGlyph = 0, adv = CGSize.zero
        CTFontGetGlyphsForCharacters(base, &ch, &g, 1)
        CTFontGetAdvancesForGlyphs(base, .horizontal, &g, &adv, 1)
        cellW = max(2, Int(adv.width.rounded()))
        let ascent = CTFontGetAscent(base), descent = CTFontGetDescent(base), leading = CTFontGetLeading(base)
        let natural = Int((ascent + descent + leading).rounded())
        cellH = max(4, natural + adjust)
        baseline = Int((descent + leading / 2).rounded()) + adjust / 2
        line = max(1, Int(CTFontGetUnderlineThickness(base).rounded()))
        pad = max(2, cellW / 3)
        underlineY = min(cellH - line, cellH - baseline + max(1, line))
        strikeY = cellH - baseline - Int(CTFontGetXHeight(base) / 2) - line / 2
        texture = FontSet.makeTexture(device)
    }
    private static func makeTexture(_ d: MTLDevice) -> MTLTexture {
        let desc = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .rgba8Unorm, width: size, height: size, mipmapped: false)
        desc.usage = .shaderRead
        return d.makeTexture(descriptor: desc)!
    }

    /// style: bit 0 negrita, bit 1 cursiva.
    func glyph(_ cp: UInt32, style: Int, wide: Bool, text: () -> String) -> Glyph {
        if cp < 128 && !wide {
            let i = Int(cp) * 4 + style
            if let g = ascii[i] { return g }
            let g = rasterize(cp, style, 1, text()); ascii[i] = g
            return g
        }
        let key = UInt64(cp) | UInt64(style) << 32 | (wide ? 1 << 34 : 0)
        if let g = cache[key] { return g }
        let g = rasterize(cp, style, wide ? 2 : 1, text())
        cache[key] = g
        return g
    }

    private func rasterize(_ cp: UInt32, _ style: Int, _ span: Int, _ text: String) -> Glyph {
        let w = cellW * span + 2 * pad, h = cellH + 2 * pad
        if penX + w > Self.size { penX = 0; penY += h }
        if penY + h > Self.size {
            texture = Self.makeTexture(device); generation += 1
            cache.removeAll(); ascii = .init(repeating: nil, count: 128 * 4); penX = 0; penY = 0
        }
        let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!,
                            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        ctx.setShouldSmoothFonts(false)
        ctx.translateBy(x: CGFloat(pad), y: CGFloat(pad))
        var isColor = false
        if BoxDrawing.handles(cp) {
            BoxDrawing.draw(cp, in: ctx, w: cellW * span, h: cellH, light: line)
        } else {
            let attrs = [kCTFontAttributeName: fonts[style], kCTForegroundColorFromContextAttributeName: true] as [CFString: Any]
            let line = CTLineCreateWithAttributedString(CFAttributedStringCreate(nil, text as CFString, attrs as CFDictionary)!)
            for run in CTLineGetGlyphRuns(line) as! [CTRun] {
                let a = CTRunGetAttributes(run) as! [CFString: Any]
                if let f = a[kCTFontAttributeName], CTFontGetSymbolicTraits(f as! CTFont).contains(.traitColorGlyphs) { isColor = true }
            }
            var asc: CGFloat = 0, desc: CGFloat = 0
            let width = CTLineGetTypographicBounds(line, &asc, &desc, nil)
            let room = CGFloat(cellW * span)
            // Los glifos de reserva más grandes que su celda se reducen y centran.
            var s = width > room + 1 ? room / width : 1
            if isColor { s = min(s, CGFloat(cellH) / (asc + desc)) }
            let foreign = isColor || s < 1 || span == 2
            let x = foreign ? (room - width * s) / 2 : 0
            let y = isColor ? (CGFloat(cellH) - (asc + desc) * s) / 2 + desc * s : CGFloat(baseline)
            ctx.setFillColor(gray: 1, alpha: 1)
            ctx.translateBy(x: x, y: y); ctx.scaleBy(x: s, y: s)
            ctx.textPosition = .zero
            CTLineDraw(line, ctx)
        }
        texture.replace(region: MTLRegionMake2D(penX, penY, w, h), mipmapLevel: 0, withBytes: ctx.data!, bytesPerRow: w * 4)
        defer { penX += w }
        return Glyph(x: Float(penX), y: Float(penY), w: Float(w), h: Float(h), isColor: isColor)
    }
}
