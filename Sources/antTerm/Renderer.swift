import AppKit
import Metal
import QuartzCore
import TerminalCore

struct Quad {
    var x: Float, y: Float, w: Float, h: Float
    var u: Float = 0, v: Float = 0, uw: Float = 0, vh: Float = 0
    var color: UInt32
    /// 0 sólido, 1 glifo, 2 emoji, 3 ondulado, 4 punteado, 5 discontinuo.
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
}

final class Renderer {
    static let device = MTLCreateSystemDefaultDevice()
    private static let shader = """
    #include <metal_stdlib>
    using namespace metal;
    struct Quad { float4 rect; float4 uv; uint color; uint kind; uint2 pad; };
    struct V { float4 pos [[position]]; float2 uv; float2 local; float4 color [[flat]]; uint kind [[flat]]; float height [[flat]]; };
    vertex V vs(uint vid [[vertex_id]], uint iid [[instance_id]], const device Quad *q [[buffer(0)]], constant float2 &size [[buffer(1)]]) {
        Quad i = q[iid];
        float2 c = float2(vid & 1, vid >> 1);
        float2 p = i.rect.xy + c * i.rect.zw;
        V o;
        o.pos = float4(p.x / size.x * 2 - 1, 1 - p.y / size.y * 2, 0, 1);
        o.uv = i.uv.xy + c * i.uv.zw; o.local = c * i.rect.zw + float2(i.rect.x, 0);
        o.color = unpack_unorm4x8_to_float(i.color); o.kind = i.kind; o.height = i.rect.w;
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
    private var back = ContiguousArray<Quad>(), front = ContiguousArray<Quad>()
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
        back.removeAll(keepingCapacity: true); front.removeAll(keepingCapacity: true)
        let cw = font.cellW, ch = font.cellH, pad = Float(font.pad), colors = t.colors
        // Cada propiedad es una llamada al motor: se leen una vez por fotograma.
        let modes = t.modes, cols = t.cols, rows = t.rows, cursorX = t.cursorX, cursorY = t.cursorY, selection = t.selection
        let baseFg = modes.reverseVideo ? colors.background : colors.foreground
        let baseBg = modes.reverseVideo ? colors.foreground : colors.background
        let topAbs = t.viewTopAbs
        let cursorVisible = modes.cursorVisible && t.viewOffset == 0 && f.preedit.isEmpty
        let blockCursor = cursorVisible && f.focused && f.cursorOn && t.cursorShape == .block
        let cursorColor = colors.cursor ?? baseFg

        colors.palette.withUnsafeBufferPointer { palette in
            for y in 0..<rows {
                guard let line = t.line(abs: topAbs + y) else { continue }
                let py = Float(f.padY + y * ch)
                let sel = selection?.columns(line: topAbs + y, cols: cols)
                let hit = f.searchMatch.flatMap { Selection(anchor: $0.start, head: $0.end).columns(line: topAbs + y, cols: cols) }
                var runStart = 0, runColor: UInt32 = 0, runOn = false
                func flush(_ end: Int) {
                    if runOn { back.append(Quad(x: Float(f.padX + runStart * cw), y: py, w: Float((end - runStart) * cw), h: Float(ch), color: runColor)) }
                }
                line.cells.withUnsafeBufferPointer { cells in
                    let count = sel != nil || hit != nil ? cols : cells.count
                    for x in 0..<count {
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
                        let px = Float(f.padX + x * cw)
                        let underCursor = blockCursor && y == cursorY && (x == cursorX || (span == 2 && x + 1 == cursorX))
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
                    flush(count)
                }
            }
        }

        // Cursor
        if cursorVisible {
            let cx = cursorX, line = t.line(abs: topAbs + cursorY)
            let onSpacer = line.map { cx < $0.cells.count && $0.cells[cx].flags.contains(.spacer) } ?? false
            let isWide = onSpacer || (line.map { cx < $0.cells.count && $0.cells[cx].flags.contains(.wide) } ?? false)
            let x = Float(f.padX + (onSpacer ? cx - 1 : cx) * cw), y = Float(f.padY + cursorY * ch)
            let w = Float(isWide ? cw * 2 : cw), h = Float(ch), lt = Float(font.line), c = rgba(cursorColor)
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
        if !f.preedit.isEmpty && t.viewOffset == 0 {
            let tmp = Terminal(cols: max(2, cols), rows: 1, scrollback: 0)
            tmp.feed(f.preedit)
            let n = max(1, tmp.cursorX)
            let start = min(cursorX, max(0, cols - n)), y = Float(f.padY + cursorY * ch)
            back.append(Quad(x: Float(f.padX + start * cw), y: y, w: Float(n * cw), h: Float(ch), color: rgba(baseBg)))
            for (i, c) in (tmp.line(abs: 0)?.cells ?? []).prefix(n).enumerated() where c.cp > 32 {
                let g = font.glyph(c.cp, style: 0, wide: c.flags.contains(.wide)) { c.text }
                front.append(Quad(x: Float(f.padX + (start + i) * cw) - pad, y: y - pad, w: g.w, h: g.h, u: g.x, v: g.y, uw: g.w, vh: g.h, color: rgba(baseFg), kind: g.isColor ? 2 : 1))
            }
            front.append(Quad(x: Float(f.padX + start * cw), y: y + Float(font.underlineY), w: Float(n * cw), h: Float(font.line), color: rgba(baseFg)))
        }
        // Indicador de posición en el historial
        if t.viewOffset > 0 {
            let total = Float(t.totalLines), area = Float(rows * ch), h = max(Float(ch), area * Float(rows) / total)
            let y = Float(f.padY) + (area - h) * Float(t.scrollbackCount - t.viewOffset) / Float(max(1, t.scrollbackCount))
            front.append(Quad(x: Float(f.padX * 2 + cols * cw) - 10, y: y, w: 6, h: h, color: rgba(baseFg, 0.45)))
        }
        clear = (baseBg, f.opacity)
        dim = f.dim > 0 ? rgba(baseBg, f.dim) : 0
    }
    private var clear: (UInt32, Double) = (0, 1)
    private var dim: UInt32 = 0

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
        let count = back.count + front.count, stride = MemoryLayout<Quad>.stride
        inflight.wait()
        next = (next + 1) % 3
        if (buffers[next]?.length ?? 0) < count * stride {
            buffers[next] = device.makeBuffer(length: max(count * stride * 3 / 2, 1 << 16), options: .storageModeShared)
        }
        guard let buf = buffers[next], let cb = queue.makeCommandBuffer() else { inflight.signal(); return nil }
        back.withUnsafeBytes { if $0.count > 0 { memcpy(buf.contents(), $0.baseAddress!, $0.count) } }
        front.withUnsafeBytes { if $0.count > 0 { memcpy(buf.contents() + back.count * stride, $0.baseAddress!, $0.count) } }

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
                enc.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4, instanceCount: count)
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
