// Draws ecoba.icns into the folder given as the first argument.
import AppKit
let out = URL(fileURLWithPath: CommandLine.arguments[1])
let set = FileManager.default.temporaryDirectory.appendingPathComponent("ecoba-\(getpid()).iconset")
try FileManager.default.createDirectory(at: set, withIntermediateDirectories: true)
func rgb(_ h: Int, _ a: CGFloat = 1) -> CGColor {
    CGColor(red: CGFloat(h >> 16 & 255) / 255, green: CGFloat(h >> 8 & 255) / 255, blue: CGFloat(h & 255) / 255, alpha: a)
}
func draw(_ px: Int, _ name: String) throws {
    let space = CGColorSpaceCreateDeviceRGB()
    let c = CGContext(data: nil, width: px, height: px, bitsPerComponent: 8, bytesPerRow: 0, space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    c.scaleBy(x: CGFloat(px) / 1024, y: CGFloat(px) / 1024)
    let body = CGPath(roundedRect: CGRect(x: 100, y: 100, width: 824, height: 824), cornerWidth: 186, cornerHeight: 186, transform: nil)
    c.saveGState(); c.addPath(body); c.clip()
    let g = CGGradient(colorsSpace: space, colors: [rgb(0x17687C), rgb(0x0B1419)] as CFArray, locations: [0, 1])!
    c.drawRadialGradient(g, startCenter: CGPoint(x: 780, y: 900), startRadius: 0, endCenter: CGPoint(x: 780, y: 900), endRadius: 900, options: .drawsAfterEndLocation)
    c.restoreGState()
    // Same broom as `logo` in src/theme.rs, in units of `r` with y pointing down.
    let r: CGFloat = 285
    c.translateBy(x: 520, y: 520); c.scaleBy(x: r, y: -r)
    if px >= 64 {
        // Sweep mark and dust, left out where they would only blur.
        c.setLineCap(.round); c.setLineWidth(0.05); c.setStrokeColor(rgb(0xB0BEC5, 0.55))
        c.addArc(center: CGPoint(x: 0.35, y: -0.5), radius: 1.52, startAngle: 0.98, endAngle: 1.5, clockwise: false)
        c.strokePath()
        for (x, y, d, a) in [(0.62, 0.55, 0.075, 0.9), (0.86, 0.33, 0.05, 0.65), (0.93, 0.62, 0.035, 0.5)] as [(CGFloat, CGFloat, CGFloat, CGFloat)] {
            c.setFillColor(rgb(0xF0F5F7, a)); c.fillEllipse(in: CGRect(x: x - d, y: y - d, width: d * 2, height: d * 2))
        }
    }
    c.rotate(by: 0.62)
    func fill(_ pts: [(CGFloat, CGFloat)], _ color: CGColor) {
        c.addLines(between: pts.map { CGPoint(x: $0.0, y: $0.1) }); c.closePath(); c.setFillColor(color); c.fillPath()
    }
    c.setLineCap(.round); c.setLineWidth(0.17); c.setStrokeColor(rgb(0xF0F5F7))
    c.move(to: CGPoint(x: 0, y: -1.1)); c.addLine(to: .zero); c.strokePath()
    fill([(-0.2, -0.06), (0.2, -0.06), (0.32, 0.16), (-0.32, 0.16)], rgb(0xF0F5F7))
    for (i, color) in [0x338CED, 0xE76624, 0x00A888].enumerated() {
        let t0 = CGFloat(i) / 3 + 0.02, t1 = CGFloat(i + 1) / 3 - 0.02
        var pts = [((t0 - 0.5) * 0.7, CGFloat(0.25)), ((t1 - 0.5) * 0.7, CGFloat(0.25))]
        for k in 0...12 {
            let t = t1 + (t0 - t1) * CGFloat(k) / 12, m = 2 * t - 1
            pts.append(((t - 0.5) * 1.4, 0.93 + 0.16 * (1 - m * m)))
        }
        fill(pts, rgb(color))
    }
    let rep = NSBitmapImageRep(cgImage: c.makeImage()!)
    try rep.representation(using: .png, properties: [:])!.write(to: set.appendingPathComponent(name))
}
for s in [16, 32, 128, 256, 512] { try draw(s, "icon_\(s)x\(s).png"); try draw(s * 2, "icon_\(s)x\(s)@2x.png") }
let p = Process()
p.executableURL = URL(fileURLWithPath: "/usr/bin/iconutil")
p.arguments = ["-c", "icns", set.path, "-o", out.appendingPathComponent("ecoba.icns").path]
try p.run(); p.waitUntilExit()
try FileManager.default.removeItem(at: set)
exit(p.terminationStatus)
