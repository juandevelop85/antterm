import CoreGraphics

/// Dibuja a medida los caracteres que deben encajar entre celdas: marcos, bloques, braille y Powerline.
/// El contexto tiene el origen en la esquina inferior izquierda de la celda, en píxeles.
enum BoxDrawing {
    static func handles(_ cp: UInt32) -> Bool {
        (0x2500...0x259F).contains(cp) || (0x2800...0x28FF).contains(cp) || (0xE0B0...0xE0B3).contains(cp)
    }

    static func draw(_ cp: UInt32, in c: CGContext, w: Int, h: Int, light t: Int) {
        let W = CGFloat(w), H = CGFloat(h)
        c.setFillColor(gray: 1, alpha: 1); c.setStrokeColor(gray: 1, alpha: 1)
        c.setLineWidth(CGFloat(t))
        c.setShouldAntialias(false)
        func rect(_ x: CGFloat, _ y: CGFloat, _ rw: CGFloat, _ rh: CGFloat) { c.fill(CGRect(x: x, y: y, width: rw, height: rh)) }
        // Centro alineado a píxeles para que rectas, arcos y celdas vecinas coincidan.
        let cx = CGFloat((w - t) / 2) + CGFloat(t) / 2, cy = CGFloat((h - t) / 2) + CGFloat(t) / 2

        switch cp {
        case 0x256D...0x2570:
            c.setShouldAntialias(true)
            let r = min(W, H) / 2
            let right = cp == 0x256D || cp == 0x2570, down = cp <= 0x256E
            let ex = right ? W : 0, ey: CGFloat = down ? 0 : H
            c.move(to: CGPoint(x: cx, y: ey))
            c.addLine(to: CGPoint(x: cx, y: cy + (down ? -r : r)))
            c.addQuadCurve(to: CGPoint(x: cx + (right ? r : -r), y: cy), control: CGPoint(x: cx, y: cy))
            c.addLine(to: CGPoint(x: ex, y: cy)); c.strokePath()
        case 0x2571...0x2573:
            c.setShouldAntialias(true)
            if cp != 0x2572 { c.move(to: .zero); c.addLine(to: CGPoint(x: W, y: H)) }
            if cp != 0x2571 { c.move(to: CGPoint(x: 0, y: H)); c.addLine(to: CGPoint(x: W, y: 0)) }
            c.strokePath()
        case 0x2500...0x257F:
            lines(boxArms[Int(cp - 0x2500)], c, w, h, t)
            let dash: (Int, Bool)? // número de huecos y si es horizontal
            switch cp {
            case 0x2504, 0x2505: dash = (3, true)
            case 0x2506, 0x2507: dash = (3, false)
            case 0x2508, 0x2509: dash = (4, true)
            case 0x250A, 0x250B: dash = (4, false)
            case 0x254C, 0x254D: dash = (2, true)
            case 0x254E, 0x254F: dash = (2, false)
            default: dash = nil
            }
            if let (n, horizontal) = dash {
                let len = horizontal ? w : h, gap = max(1, len / (n * 3))
                for i in 1...n {
                    let e = CGFloat(len * i / n - gap)
                    c.clear(horizontal ? CGRect(x: e, y: 0, width: CGFloat(gap), height: H) : CGRect(x: 0, y: e, width: W, height: CGFloat(gap)))
                }
            }
        case 0x2580: rect(0, (H / 2).rounded(), W, H - (H / 2).rounded())
        case 0x2581...0x2588: rect(0, 0, W, (H * CGFloat(cp - 0x2580) / 8).rounded())
        case 0x2589...0x258F: rect(0, 0, (W * CGFloat(0x2590 - cp) / 8).rounded(), H)
        case 0x2590: rect((W / 2).rounded(), 0, W - (W / 2).rounded(), H)
        case 0x2591...0x2593: c.setFillColor(gray: 1, alpha: CGFloat(cp - 0x2590) * 0.25); rect(0, 0, W, H)
        case 0x2594: let e = (H / 8).rounded(); rect(0, H - e, W, e)
        case 0x2595: let e = (W / 8).rounded(); rect(W - e, 0, e, H)
        case 0x2596...0x259F:
            // Bits: 1 sup. izq., 2 sup. der., 4 inf. izq., 8 inf. der.
            let q = [4, 8, 1, 1 | 4 | 8, 1 | 8, 1 | 2 | 4, 1 | 2 | 8, 2, 2 | 4, 2 | 4 | 8][Int(cp - 0x2596)]
            let mx = (W / 2).rounded(), my = (H / 2).rounded()
            if q & 1 != 0 { rect(0, my, mx, H - my) }
            if q & 2 != 0 { rect(mx, my, W - mx, H - my) }
            if q & 4 != 0 { rect(0, 0, mx, my) }
            if q & 8 != 0 { rect(mx, 0, W - mx, my) }
        case 0x2800...0x28FF:
            c.setShouldAntialias(true)
            let d = min(W / 4, H / 8) * 1.3
            for (bit, pos) in [(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (1, 2), (0, 3), (1, 3)].enumerated() where cp & (1 << UInt32(bit)) != 0 {
                let x = W * (pos.0 == 0 ? 0.27 : 0.73), y = H * (1 - (CGFloat(pos.1) + 0.5) / 4)
                c.fillEllipse(in: CGRect(x: x - d / 2, y: y - d / 2, width: d, height: d))
            }
        case 0xE0B0...0xE0B3:
            c.setShouldAntialias(true)
            let l = cp >= 0xE0B2, a: CGFloat = l ? W : 0, b: CGFloat = l ? 0 : W
            c.move(to: CGPoint(x: a, y: H)); c.addLine(to: CGPoint(x: b, y: H / 2)); c.addLine(to: CGPoint(x: a, y: 0))
            if cp % 2 == 0 { c.closePath(); c.fillPath() } else { c.strokePath() }
        default: break
        }
    }

    /// Brazos hacia arriba, derecha, abajo e izquierda; 1 fino, 2 grueso, 3 doble.
    private static func lines(_ bits: UInt8, _ c: CGContext, _ w: Int, _ h: Int, _ t: Int) {
        let arm = (0..<4).map { Int(bits >> (2 * $0)) & 3 }
        for d in 0..<4 where arm[d] != 0 {
            let vertical = d % 2 == 0, positive = d == 0 || d == 1 // arriba y derecha crecen
            let len = vertical ? h : w, across = vertical ? w : h
            let mid = (len - t) / 2, amid = (across - t) / 2
            /// Rellena desde `from` (relativo al centro, en el sentido del brazo) hasta el borde.
            func bar(from: Int, offset: Int, thick: Int) {
                let lo = positive ? mid + from : 0, hi = positive ? len : mid + t - from
                let a = amid + offset - (thick - t) / 2
                c.fill(vertical ? CGRect(x: a, y: lo, width: thick, height: hi - lo) : CGRect(x: lo, y: a, width: hi - lo, height: thick))
            }
            let sideA = arm[vertical ? 1 : 0], sideB = arm[vertical ? 3 : 2] // perpendiculares: positivo y negativo
            let opposite = arm[(d + 2) % 4]
            if arm[d] == 3 {
                for (side, other, off) in [(sideA, sideB, t), (sideB, sideA, -t)] {
                    bar(from: side == 3 ? t : side != 0 ? 0 : other == 3 ? -t : 0, offset: off, thick: t)
                }
            } else {
                let thick = arm[d] == 2 ? 2 * t : t
                let from: Int
                if sideA == 3 && sideB == 3 { from = opposite != 0 ? 0 : t }
                else if sideA == 3 || sideB == 3 { from = -t }
                else { from = max(sideA, sideB) == 2 ? -(t / 2) : 0 }
                bar(from: from, offset: 0, thick: thick)
            }
        }
    }
}
