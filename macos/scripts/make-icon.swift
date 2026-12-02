// Draws Kurt's application icon into an .iconset directory:
//
//   swift scripts/make-icon.swift build/AppIcon.iconset && iconutil -c icns build/AppIcon.iconset
//
// The mark is the one of the old interface, on a 32-unit grid: a fixed stem,
// the bar of the turnstile ⊢ and the two diagonals of a K. Here the stem
// and the diagonals are drawn in paper white and the bar in the accent, on
// a dark tile of the standard macOS icon shape.

import AppKit

let out = CommandLine.arguments.count > 1 ? CommandLine.arguments[1] : "AppIcon.iconset"
try? FileManager.default.createDirectory(atPath: out, withIntermediateDirectories: true)

func color(_ hex: UInt32, _ alpha: CGFloat = 1) -> CGColor {
    CGColor(srgbRed: CGFloat((hex >> 16) & 0xff) / 255, green: CGFloat((hex >> 8) & 0xff) / 255, blue: CGFloat(hex & 0xff) / 255, alpha: alpha)
}

func draw(size: Int) -> Data? {
    let s = CGFloat(size)
    guard let ctx = CGContext(data: nil, width: size, height: size, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return nil }
    let unit = s / 1024
    // The tile: 824 of 1024 units, centred, with the usual corner radius.
    let tile = CGRect(x: 100 * unit, y: 100 * unit, width: 824 * unit, height: 824 * unit)
    let path = CGPath(roundedRect: tile, cornerWidth: 185 * unit, cornerHeight: 185 * unit, transform: nil)
    ctx.saveGState()
    ctx.setShadow(offset: CGSize(width: 0, height: -10 * unit), blur: 28 * unit, color: color(0x000000, 0.35))
    ctx.addPath(path)
    ctx.setFillColor(color(0x17181d))
    ctx.fillPath()
    ctx.restoreGState()
    ctx.saveGState()
    ctx.addPath(path)
    ctx.clip()
    let gradient = CGGradient(colorsSpace: CGColorSpace(name: CGColorSpace.sRGB), colors: [color(0x2a2c38), color(0x121318)] as CFArray, locations: [0, 1])!
    ctx.drawLinearGradient(gradient, start: CGPoint(x: tile.midX, y: tile.maxY), end: CGPoint(x: tile.midX, y: tile.minY), options: [])
    // A faint rim of light along the top edge.
    ctx.addPath(path)
    ctx.setStrokeColor(color(0xffffff, 0.08))
    ctx.setLineWidth(6 * unit)
    ctx.strokePath()
    ctx.restoreGState()

    // The mark: 32-unit grid mapped onto the middle of the tile, y flipped.
    let g = 824 * unit / 32 * 0.62
    let ox = tile.midX - 16 * g - 0.6 * g
    let oy = tile.midY + 15.5 * g
    func p(_ x: CGFloat, _ y: CGFloat) -> CGPoint { CGPoint(x: ox + x * g, y: oy - y * g) }
    ctx.setLineCap(.butt)
    ctx.setLineJoin(.miter)
    ctx.setMiterLimit(8)
    ctx.setLineWidth(3 * g)
    ctx.setStrokeColor(color(0xf4efe4))
    ctx.move(to: p(8.5, 5)); ctx.addLine(to: p(8.5, 26))
    ctx.strokePath()
    ctx.move(to: p(23, 5)); ctx.addLine(to: p(10, 15.5)); ctx.addLine(to: p(23, 26))
    ctx.strokePath()
    ctx.setStrokeColor(color(0x9aa6ff))
    ctx.move(to: p(10, 15.5)); ctx.addLine(to: p(24, 15.5))
    ctx.strokePath()

    guard let image = ctx.makeImage() else { return nil }
    let rep = NSBitmapImageRep(cgImage: image)
    return rep.representation(using: .png, properties: [:])
}

for (points, scales) in [(16, [1, 2]), (32, [1, 2]), (128, [1, 2]), (256, [1, 2]), (512, [1, 2])] {
    for scale in scales {
        let name = scale == 1 ? "icon_\(points)x\(points).png" : "icon_\(points)x\(points)@2x.png"
        if let data = draw(size: points * scale) {
            try? data.write(to: URL(fileURLWithPath: out).appendingPathComponent(name))
        }
    }
}
// A large copy for the homepage and the disk image.
if let data = draw(size: 1024) {
    try? data.write(to: URL(fileURLWithPath: out).deletingLastPathComponent().appendingPathComponent("AppIcon-1024.png"))
}
