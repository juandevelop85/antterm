import AppKit
import Metal
import QuartzCore
import TerminalCore

struct Quad {
    var x: Float, y: Float, w: Float, h: Float
    var u: Float = 0, v: Float = 0, uw: Float = 0, vh: Float = 0
    var color: UInt32
    /// 0 sólido, 1 glifo, 2 emoji, 3 ondulado, 4 punteado, 5 discontinuo, 6 marco redondeado (u: radio, v: grosor).
    var kind: UInt32 = 0
    var pad0: UInt32 = 0, pad1: UInt32 = 0
}

struct FrameState {
    var focused = true, cursorOn = true
    var preedit = ""
    var theme = Theme()
    var boldIsBright = false
    var opacity = 1.0, dim = 0.0
    var padX = 0, padY = 0
    var hoverLink: UInt16 = 0
    var searchMatch: SearchMatch?
    /// Píxeles por punto, para los marcos.
    var scale = 2.0
    var selectedCard: UInt32?
    /// Tarjeta bajo el ratón, y su botón.
    var hoverCard: UInt32?, hoverButton: CardAction?

    func px(_ points: Double) -> Int { Int((points * scale).rounded()) }
    /// Si caben los lados del marco, y sus bordes contra los de la ventana.
    var hasSides: Bool { padX >= px(CardLook.minPadding) }
    /// Del borde de la ventana al marco: queda más cerca de él que del texto.
    var side: Int { padX * 3 / 8 }
    var hasEnds: Bool { padY >= px(CardLook.minPadding) }
}

/// Medidas de las tarjetas, en puntos.
enum CardLook {
    static let header = 6.0, gap = 10.0, radius = 6.0, line = 1.0, selectedLine = 2.0
    /// Lo que el marco sale de la tarjeta por arriba y por abajo: entre dos marcos quedan siempre 4 pt.
    static let reach = 3.0
    /// Del borde de la cabecera a su texto. Queda más cerca del marco que del comando.
    static let headerText = 2.0
    /// Con menos margen no cabe el marco.
    static let minPadding = 4.0
}

final class Renderer {
    static let device = MTLCreateSystemDefaultDevice()
    private static let shader = """
    #include <metal_stdlib>
    using namespace metal;
    struct Quad { float4 rect; float4 uv; uint color; uint kind; uint2 pad; };
    struct V { float4 pos [[position]]; float2 uv; float2 local; float4 color [[flat]]; uint kind [[flat]]; float height [[flat]]; float4 rect [[flat]]; };
    vertex V vs(uint vid [[vertex_id]], uint iid [[instance_id]], const device Quad *q [[buffer(0)]], constant float2 &size [[buffer(1)]]) {
        Quad i = q[iid];
        float2 c = float2(vid & 1, vid >> 1);
        float2 p = i.rect.xy + c * i.rect.zw;
        V o;
        o.pos = float4(p.x / size.x * 2 - 1, 1 - p.y / size.y * 2, 0, 1);
        o.uv = i.uv.xy + c * i.uv.zw; o.local = c * i.rect.zw + float2(i.rect.x, 0);
        o.color = unpack_unorm4x8_to_float(i.color); o.kind = i.kind; o.height = i.rect.w; o.rect = i.rect;
        return o;
    }
    fragment float4 fs(V in [[stage_in]], texture2d<float> atlas [[texture(0)]]) {
        constexpr sampler s(coord::pixel, filter::nearest);
        float a = in.color.a;
        if (in.kind == 1) { a *= atlas.sample(s, in.uv).a; }
        else if (in.kind == 2) { return atlas.sample(s, in.uv) * a; }
        else if (in.kind == 3) {
            float h = in.height, amp = h * 0.32;
            float y = h * 0.5 + amp * sin(in.local.x * 6.2831853 / (h * 2.0));
            a *= clamp(h * 0.18 + 0.5 - abs(in.local.y - y) * 0.8, 0.0, 1.0);
        }
        else if (in.kind == 4) { if (fmod(in.local.x, in.height * 2) >= in.height) discard_fragment(); }
        else if (in.kind == 6) {
            float2 mid = in.rect.zw * 0.5, q = abs(in.pos.xy - in.rect.xy - mid) - mid + in.uv.x;
            float d = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - in.uv.x;
            a *= clamp(0.5 - d, 0.0, 1.0) - clamp(0.5 - d - in.uv.y, 0.0, 1.0);
        }
        else if (in.kind == 5) { if (fmod(in.local.x, in.height * 6) >= in.height * 4) discard_fragment(); }
        return float4(in.color.rgb * a, a);
    }
    """
    private static let shared: (MTLCommandQueue, MTLRenderPipelineState)? = {
        guard let d = device, let q = d.makeCommandQueue() else { return nil }
        do {
            let lib = try d.makeLibrary(source: shader, options: nil)
            let p = MTLRenderPipelineDescriptor()
            p.vertexFunction = lib.makeFunction(name: "vs"); p.fragmentFunction = lib.makeFunction(name: "fs")
            let a = p.colorAttachments[0]!
            a.pixelFormat = .bgra8Unorm; a.isBlendingEnabled = true
            a.sourceRGBBlendFactor = .one; a.sourceAlphaBlendFactor = .one
            a.destinationRGBBlendFactor = .oneMinusSourceAlpha; a.destinationAlphaBlendFactor = .oneMinusSourceAlpha
            return (q, try d.makeRenderPipelineState(descriptor: p))
        } catch { NSLog("antTerm: Metal no disponible: \(error)"); return nil }
    }()
    static var isAvailable: Bool { shared != nil }

    var font: FontSet
    /// Marcos, fondos y texto, en el orden en que se dibujan.
    private var edges = ContiguousArray<Quad>(), back = ContiguousArray<Quad>(), front = ContiguousArray<Quad>()
    private let inflight = DispatchSemaphore(value: 3)
    private var buffers = [MTLBuffer?](repeating: nil, count: 3), next = 0

    init(font: FontSet) { self.font = font }

    // MARK: Construcción del fotograma (con el terminal bloqueado)

    @inline(__always) private func rgba(_ c: UInt32, _ a: Double = 1) -> UInt32 {
        (c >> 16 & 0xFF) | (c & 0xFF00) | (c & 0xFF) << 16 | UInt32(a * 255) << 24
    }
    @inline(__always) private func resolve(_ c: UInt32, _ fallback: UInt32, _ p: UnsafeBufferPointer<UInt32>) -> UInt32 {
        c == 0 ? fallback : c >> 24 == 1 ? p[Int(c & 0xFF)] : c & 0xFFFFFF
    }

    func build(_ t: Terminal, _ f: FrameState) {
        var gen = font.generation
        for _ in 0..<3 {
            buildOnce(t, f)
            if gen == font.generation { return } // si el atlas se vació a mitad, se repite
            gen = font.generation
        }
    }

    private func buildOnce(_ t: Terminal, _ f: FrameState) {
        edges.removeAll(keepingCapacity: true); back.removeAll(keepingCapacity: true); front.removeAll(keepingCapacity: true)
        let cw = font.cellW, ch = font.cellH, pad = Float(font.pad), colors = t.colors
        // Cada propiedad es una llamada al motor: se leen una vez por fotograma.
        let modes = t.modes, cols = t.cols, area = t.rows * ch, selection = t.selection, view = t.layout()
        let baseFg = modes.reverseVideo ? colors.background : colors.foreground
        let baseBg = modes.reverseVideo ? colors.foreground : colors.background
        let cursor = view.cursor, cursorLine = cursor == nil ? -1 : t.firstAbsLine + t.scrollbackCount + t.cursorY
        let cursorVisible = modes.cursorVisible && cursor != nil && f.preedit.isEmpty
        let blockCursor = cursorVisible && f.focused && f.cursorOn && t.cursorShape == .block
        var cursorCells = (from: cursor?.x ?? 0, count: 1) // el cursor cubre entero un carácter ancho
        let cursorColor = colors.cursor ?? baseFg

        colors.palette.withUnsafeBufferPointer { palette in
            for r in view.rows {
                guard let line = t.line(abs: r.line) else { continue }
                let py = Float(f.padY + r.y), left = f.padX - r.from * cw
                let cursorX = r.line == cursorLine ? cursor!.x + r.from : -1
                let sel = selection.flatMap { t.columns(of: $0, line: r.line) }
                let hit = f.searchMatch.flatMap { Selection(anchor: $0.start, head: $0.end).columns(line: r.line, cols: cols) }
                var runStart = 0, runColor: UInt32 = 0, runOn = false
                func flush(_ end: Int) {
                    if runOn { back.append(Quad(x: Float(left + runStart * cw), y: py, w: Float((end - runStart) * cw), h: Float(ch), color: runColor)) }
                }
                line.cells.withUnsafeBufferPointer { cells in
                    if cursorX >= 0, cursorX < cells.count {
                        if cells[cursorX].flags.contains(.spacer) { cursorCells = (cursorCells.from - 1, 2) }
                        else if cells[cursorX].flags.contains(.wide) { cursorCells.count = 2 }
                    }
                    let end = max(r.from, min(r.to, sel != nil || hit != nil ? cols : cells.count))
                    runStart = r.from
                    for x in r.from..<end {
                        let c = x < cells.count ? cells[x] : Cell()
                        let flags = c.flags
                        var fgc = c.fg
                        if f.boldIsBright, flags.contains(.bold), fgc >> 24 == 1, fgc & 0xFF < 8 { fgc += 8 }
                        var fg = resolve(fgc, baseFg, palette), bg = resolve(c.bg, baseBg, palette)
                        var hasBg = c.bg != 0
                        if flags.contains(.inverse) { swap(&fg, &bg); hasBg = true }
                        if let s = sel, s.contains(x) { bg = f.theme.selectionBackground; if let sf = f.theme.selectionForeground { fg = sf }; hasBg = true }
                        if let s = hit, s.contains(x) { bg = 0xF2C14E; fg = 0x1A1A1A; hasBg = true }
                        let color = rgba(bg)
                        if hasBg != runOn || (hasBg && color != runColor) { flush(x); runStart = x; runColor = color; runOn = hasBg }

                        if c.cp == 0 && flags.rawValue & ~0x2300 == 0 && c.link == 0 || flags.contains(.spacer) { continue }
                        let span = flags.contains(.wide) ? 2 : 1
                        let px = Float(left + x * cw)
                        let underCursor = blockCursor && (x == cursorX || (span == 2 && x + 1 == cursorX))
                        if underCursor { fg = bg == cursorColor ? baseFg : bg }
                        let ink = rgba(fg, flags.contains(.faint) ? 0.55 : 1)
                        if c.cp > 32 && !flags.contains(.invisible) {
                            let style = Int(flags.rawValue & 1) | Int(flags.rawValue >> 1 & 2)
                            let g = font.glyph(c.cp, style: style, wide: span == 2) { c.text }
                            front.append(Quad(x: px - pad, y: py - pad, w: g.w, h: g.h, u: g.x, v: g.y, uw: g.w, vh: g.h, color: ink, kind: g.isColor ? 2 : 1))
                        }
                        let w = Float(span * cw), lt = Float(font.line)
                        var ul = flags.underline
                        if ul == 0, c.link != 0, c.link == f.hoverLink { ul = 1 }
                        if ul != 0 {
                            let uc = c.ul == 0 ? ink : rgba(resolve(c.ul, fg, palette))
                            let uy = py + Float(font.underlineY)
                            switch ul {
                            case 2:
                                front.append(Quad(x: px, y: min(uy, py + Float(ch) - lt * 3), w: w, h: lt, color: uc))
                                front.append(Quad(x: px, y: min(uy, py + Float(ch) - lt * 3) + lt * 2, w: w, h: lt, color: uc))
                            case 3: let h = max(4, lt * 4); front.append(Quad(x: px, y: min(uy, py + Float(ch) - h), w: w, h: h, color: uc, kind: 3))
                            case 4, 5: front.append(Quad(x: px, y: uy, w: w, h: lt, color: uc, kind: UInt32(ul)))
                            default: front.append(Quad(x: px, y: uy, w: w, h: lt, color: uc))
                            }
                        }
                        if flags.contains(.strike) { front.append(Quad(x: px, y: py + Float(font.strikeY), w: w, h: lt, color: ink)) }
                        if flags.contains(.overline) { front.append(Quad(x: px, y: py, w: w, h: lt, color: ink)) }
                    }
                    flush(end)
                }
            }
        }

        // Cursor
        if cursorVisible, let cursor {
            let x = Float(f.padX + cursorCells.from * cw), y = Float(f.padY + cursor.y)
            let w = Float(cursorCells.count * cw), h = Float(ch), lt = Float(font.line), c = rgba(cursorColor)
            if !f.focused {
                front.append(Quad(x: x, y: y, w: w, h: lt, color: c)); front.append(Quad(x: x, y: y + h - lt, w: w, h: lt, color: c))
                front.append(Quad(x: x, y: y, w: lt, h: h, color: c)); front.append(Quad(x: x + w - lt, y: y, w: lt, h: h, color: c))
            } else if f.cursorOn {
                switch t.cursorShape {
                case .block: back.append(Quad(x: x, y: y, w: w, h: h, color: c))
                case .bar: front.append(Quad(x: x, y: y, w: max(2, lt * 1.5), h: h, color: c))
                case .underline: front.append(Quad(x: x, y: y + h - lt * 2, w: w, h: lt * 2, color: c))
                }
            }
        }
        // Texto en composición (teclas muertas, IME)
        if !f.preedit.isEmpty, let cursor {
            let tmp = Terminal(cols: max(2, cols), rows: 1, scrollback: 0)
            tmp.feed(f.preedit)
            let n = max(1, tmp.cursorX)
            let start = min(cursor.x, max(0, cols - n)), y = Float(f.padY + cursor.y)
            back.append(Quad(x: Float(f.padX + start * cw), y: y, w: Float(n * cw), h: Float(ch), color: rgba(baseBg)))
            for (i, c) in (tmp.line(abs: 0)?.cells ?? []).prefix(n).enumerated() where c.cp > 32 {
                let g = font.glyph(c.cp, style: 0, wide: c.flags.contains(.wide)) { c.text }
                front.append(Quad(x: Float(f.padX + (start + i) * cw) - pad, y: y - pad, w: g.w, h: g.h, u: g.x, v: g.y, uw: g.w, vh: g.h, color: rgba(baseFg), kind: g.isColor ? 2 : 1))
            }
            front.append(Quad(x: Float(f.padX + start * cw), y: y + Float(font.underlineY), w: Float(n * cw), h: Float(font.line), color: rgba(baseFg)))
        }
        // Indicador de posición en el historial
        if let (above, total) = view.scroll {
            let area = Double(area), h = Float(max(Double(ch), area * area / Double(total)))
            let y = Float(f.padY) + (Float(area) - h) * Float(Double(above) / max(1, Double(total) - area))
            // Con marcos, va centrado sobre su lado derecho.
            let right = f.padX * 2 + cols * cw, x = view.frames.isEmpty || !f.hasSides ? right - 10 : right - f.side - f.px(CardLook.line / 2) - 3
            front.append(Quad(x: Float(x), y: y, w: 6, h: h, color: rgba(baseFg, 0.45)))
        }
        let texts = drawCards(t, f, view, area: area, ink: baseFg, accent: cursorColor, red: colors.palette[1])
        // Solo se recorta el borde que corta una fila o una cabecera: en los demás, un glifo puede sobresalir un poco de su celda.
        let cutTop = (view.rows.first.map { $0.y < 0 } ?? false) || texts.contains { $0 < 0 }
        let cutBottom = (view.rows.last.map { $0.y + ch > area } ?? false) || texts.contains { $0 + ch > area }
        clip = (cutTop ? f.padY : 0)..<(cutBottom ? f.padY + area : .max)
        clear = (baseBg, f.opacity)
        dim = f.dim > 0 ? rgba(baseBg, f.dim) : 0
    }

    /// Marcos y cabeceras. Devuelve dónde empieza el texto de cada cabecera, desde el borde de la rejilla.
    private func drawCards(_ t: Terminal, _ f: FrameState, _ view: Layout, area: Int, ink: UInt32, accent: UInt32, red: UInt32) -> [Int] {
        let cw = font.cellW, ch = font.cellH, pad = Float(font.pad)
        let reach = f.px(CardLook.reach), thin = max(1, f.px(CardLook.line)), width = f.padX * 2 + t.cols * cw
        // Lo que queda fuera de la ventana no importa, pero su esquina no puede verse.
        let above = -f.px(20), below = f.padY * 2 + area + ch + f.px(20)
        var texts: [Int] = []
        for c in view.frames {
            let selected = c.card == f.selectedCard, line = selected ? max(2, f.px(CardLook.selectedLine)) : thin, grow = line - thin
            let color = selected || c.state == .writing && f.selectedCard == nil ? rgba(accent) : c.failed ? rgba(red) : rgba(ink, 0.25)
            var top = c.top - reach - grow, bottom = c.bottom + reach + grow
            // Sin margen, los bordes de la primera y la última quedan fuera.
            if !f.hasEnds { if top < 0 { top = above }; if bottom > area { bottom = below } }
            top = max(top + f.padY, above); bottom = min(bottom + f.padY, below)
            if f.hasSides {
                let x = f.side - grow
                edges.append(Quad(x: Float(x), y: Float(top), w: Float(width - 2 * x), h: Float(bottom - top), u: Float(f.px(CardLook.radius) + grow), v: Float(line), color: color, kind: 6))
            } else {
                for y in [top, bottom - line] { edges.append(Quad(x: 0, y: Float(y), w: Float(width), h: Float(line), color: color)) }
            }

            let hot = selected || c.card == f.hoverCard
            guard let y = c.header, let h = t.cardHeader(c.card, buttons: hot) else { continue }
            let text = y + f.px(CardLook.headerText), py = Float(f.padY + text)
            texts.append(text)
            for (x, cell) in h.cells.enumerated() where cell.cp > 32 {
                let button = h.buttons.first { ($0.from..<$0.to).contains(x) }
                let color = if let button {
                    !button.enabled ? rgba(ink, 0.35) : button.action == f.hoverButton && c.card == f.hoverCard ? rgba(accent) : rgba(ink)
                } else { cell.fg == 0 ? rgba(ink, 0.7) : rgba(red) }
                let g = font.glyph(cell.cp, style: 0, wide: cell.flags.contains(.wide)) { cell.text }
                front.append(Quad(x: Float(f.padX + x * cw) - pad, y: py - pad, w: g.w, h: g.h, u: g.x, v: g.y, uw: g.w, vh: g.h, color: color, kind: g.isColor ? 2 : 1))
            }
        }
        return texts
    }
    private var clear: (UInt32, Double) = (0, 1)
    private var dim: UInt32 = 0
    /// Alturas en las que se puede dibujar el texto.
    private var clip = 0..<Int.max

    // MARK: Envío a la GPU

    func draw(to layer: CAMetalLayer, synchronous: Bool) {
        guard layer.drawableSize.width > 0, let drawable = layer.nextDrawable() else { return }
        guard let cb = encode(drawable.texture) else { return }
        if synchronous {
            cb.commit(); cb.waitUntilScheduled(); drawable.present()
        } else { cb.present(drawable); cb.commit() }
    }

    private func encode(_ target: MTLTexture) -> MTLCommandBuffer? {
        guard let (queue, pipeline) = Self.shared, let device = Self.device else { return nil }
        var size = SIMD2<Float>(Float(target.width), Float(target.height))
        if dim != 0 { front.append(Quad(x: 0, y: 0, w: size.x, h: size.y, color: dim)) }
        let frames = edges.count, count = frames + back.count + front.count, stride = MemoryLayout<Quad>.stride
        inflight.wait()
        next = (next + 1) % 3
        if (buffers[next]?.length ?? 0) < count * stride {
            buffers[next] = device.makeBuffer(length: max(count * stride * 3 / 2, 1 << 16), options: .storageModeShared)
        }
        guard let buf = buffers[next], let cb = queue.makeCommandBuffer() else { inflight.signal(); return nil }
        edges.withUnsafeBytes { if $0.count > 0 { memcpy(buf.contents(), $0.baseAddress!, $0.count) } }
        back.withUnsafeBytes { if $0.count > 0 { memcpy(buf.contents() + frames * stride, $0.baseAddress!, $0.count) } }
        front.withUnsafeBytes { if $0.count > 0 { memcpy(buf.contents() + (frames + back.count) * stride, $0.baseAddress!, $0.count) } }

        let pass = MTLRenderPassDescriptor()
        let (bg, a) = clear
        func ch(_ s: UInt32) -> Double { Double(bg >> s & 0xFF) / 255 * a }
        pass.colorAttachments[0].texture = target
        pass.colorAttachments[0].loadAction = .clear; pass.colorAttachments[0].storeAction = .store
        pass.colorAttachments[0].clearColor = MTLClearColor(red: ch(16), green: ch(8), blue: ch(0), alpha: a)
        let sem = inflight
        cb.addCompletedHandler { _ in sem.signal() }
        if let enc = cb.makeRenderCommandEncoder(descriptor: pass) {
            if count > 0 {
                enc.setRenderPipelineState(pipeline)
                enc.setVertexBuffer(buf, offset: 0, index: 0)
                enc.setVertexBytes(&size, length: 8, index: 1)
                enc.setFragmentTexture(font.texture, index: 0)
                let top = min(clip.lowerBound, target.height), bottom = min(clip.upperBound, target.height), veil = dim == 0 ? 0 : 1
                func draw(_ from: Int, _ n: Int, _ top: Int, _ bottom: Int) {
                    guard n > 0, bottom > top else { return }
                    enc.setScissorRect(MTLScissorRect(x: 0, y: top, width: target.width, height: bottom - top))
                    enc.setVertexBufferOffset(from * stride, index: 0)
                    enc.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4, instanceCount: n)
                }
                // Los marcos y el velo cubren también los márgenes.
                draw(0, frames, 0, target.height)
                draw(frames, count - frames - veil, top, bottom)
                draw(count - veil, veil, 0, target.height)
            }
            enc.endEncoding()
        }
        return cb
    }

    /// Dibuja el mismo fotograma en una imagen (prueba de humo).
    func snapshot(width: Int, height: Int) -> CGImage? {
        let d = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .bgra8Unorm, width: width, height: height, mipmapped: false)
        d.usage = [.renderTarget, .shaderRead]; d.storageMode = .shared
        guard let tex = Self.device?.makeTexture(descriptor: d), let cb = encode(tex) else { return nil }
        cb.commit(); cb.waitUntilCompleted()
        guard cb.status == .completed else { return nil }
        var bytes = [UInt8](repeating: 0, count: width * height * 4)
        tex.getBytes(&bytes, bytesPerRow: width * 4, from: MTLRegionMake2D(0, 0, width, height), mipmapLevel: 0)
        let info = CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue
        return bytes.withUnsafeMutableBytes {
            CGContext(data: $0.baseAddress, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
                      space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: info)?.makeImage()
        }
    }
}
