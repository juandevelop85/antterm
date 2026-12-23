// Dibuja el icono propio: swiftc make_icon.swift && ./make_icon carpeta.iconset
import AppKit
let out = CommandLine.arguments[1]
for (pt, s) in [(16, 1), (16, 2), (32, 1), (32, 2), (128, 1), (128, 2), (256, 1), (256, 2), (512, 1), (512, 2)] {
    let n = pt * s, k = CGFloat(n) / 1024
    let c = CGContext(data: nil, width: n, height: n, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    c.scaleBy(x: k, y: k)
    c.addPath(CGPath(roundedRect: CGRect(x: 100, y: 100, width: 824, height: 824), cornerWidth: 185, cornerHeight: 185, transform: nil)); c.clip()
    let g = CGGradient(colorsSpace: nil, colors: [CGColor(red: 0.16, green: 0.2, blue: 0.36, alpha: 1), CGColor(red: 0.05, green: 0.06, blue: 0.1, alpha: 1)] as CFArray, locations: nil)!
    c.drawLinearGradient(g, start: CGPoint(x: 0, y: 924), end: CGPoint(x: 300, y: 100), options: [.drawsBeforeStartLocation, .drawsAfterEndLocation])
    // Hormiga vista desde arriba; sus antenas son el «>» del prompt.
    let amber = CGColor(red: 1, green: 0.76, blue: 0.38, alpha: 1)
    c.setLineCap(.round); c.setLineJoin(.round)
    c.setStrokeColor(amber); c.setLineWidth(26)
    for side in [CGFloat(1), -1] {
        for (x0, x1, x2) in [(535, 480, 440), (565, 585, 600), (595, 690, 765)] as [(CGFloat, CGFloat, CGFloat)] {
            c.addLines(between: [CGPoint(x: x0, y: 512), CGPoint(x: x1, y: 512 + side * 135), CGPoint(x: x2, y: 512 + side * 215)]); c.strokePath()
        }
    }
    c.setFillColor(amber)
    for (x, rx, ry) in [(445, 66, 62), (565, 68, 46), (735, 118, 86)] as [(CGFloat, CGFloat, CGFloat)] {
        c.fillEllipse(in: CGRect(x: x - rx, y: 512 - ry, width: rx * 2, height: ry * 2))
    }
    c.setStrokeColor(CGColor(red: 0.56, green: 0.72, blue: 1, alpha: 1)); c.setLineWidth(62)
    c.addLines(between: [CGPoint(x: 215, y: 680), CGPoint(x: 375, y: 512), CGPoint(x: 215, y: 344)]); c.strokePath()
    try! NSBitmapImageRep(cgImage: c.makeImage()!).representation(using: .png, properties: [:])!
        .write(to: URL(fileURLWithPath: "\(out)/icon_\(pt)x\(pt)\(s == 2 ? "@2x" : "").png"))
}
