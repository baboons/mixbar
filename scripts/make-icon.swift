// Renders Mixbar's icon: three glowing faders on a deep indigo squircle.
// Usage: swift scripts/make-icon.swift <out-dir>
// Writes <out-dir>/AppIcon.icns (via iconutil) and <out-dir>/icon-512.png (README, Raycast).
import AppKit

let outDir = URL(fileURLWithPath: CommandLine.arguments.count > 1 ? CommandLine.arguments[1] : ".")
try FileManager.default.createDirectory(at: outDir, withIntermediateDirectories: true)

func rgb(_ hex: UInt32, _ alpha: CGFloat = 1) -> CGColor {
    CGColor(srgbRed: CGFloat((hex >> 16) & 0xFF) / 255, green: CGFloat((hex >> 8) & 0xFF) / 255,
            blue: CGFloat(hex & 0xFF) / 255, alpha: alpha)
}

/// Apple-style continuous-corner squircle (a superellipse).
func squircle(_ r: CGRect, exponent n: CGFloat = 5) -> CGPath {
    let path = CGMutablePath()
    let steps = 720
    for i in 0...steps {
        let t = CGFloat(i) / CGFloat(steps) * 2 * .pi
        let c = cos(t), s = sin(t)
        let p = CGPoint(x: r.midX + r.width / 2 * copysign(pow(abs(c), 2 / n), c),
                        y: r.midY + r.height / 2 * copysign(pow(abs(s), 2 / n), s))
        if i == 0 { path.move(to: p) } else { path.addLine(to: p) }
    }
    path.closeSubpath()
    return path
}

func linear(_ ctx: CGContext, _ colors: [CGColor], from: CGPoint, to: CGPoint) {
    let g = CGGradient(colorsSpace: CGColorSpace(name: CGColorSpace.sRGB), colors: colors as CFArray, locations: nil)!
    ctx.drawLinearGradient(g, start: from, end: to, options: [.drawsBeforeStartLocation, .drawsAfterEndLocation])
}

func render(size: Int) -> NSBitmapImageRep {
    let rep = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: size, pixelsHigh: size, bitsPerSample: 8, samplesPerPixel: 4,
        hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
    let ctx = NSGraphicsContext.current!.cgContext
    let s = CGFloat(size)
    let u = s / 1024 // design unit: 1024 canvas, 824 body (macOS icon grid)

    let body = CGRect(x: 100 * u, y: 100 * u, width: 824 * u, height: 824 * u)
    let shape = squircle(body)

    // Drop shadow.
    ctx.saveGState()
    ctx.setShadow(offset: CGSize(width: 0, height: -10 * u), blur: 28 * u, color: rgb(0x000000, 0.45))
    ctx.addPath(shape)
    ctx.setFillColor(rgb(0x12142A))
    ctx.fillPath()
    ctx.restoreGState()

    // Background: indigo gradient, violet glow from below, glassy top sheen.
    ctx.saveGState()
    ctx.addPath(shape)
    ctx.clip()
    linear(ctx, [rgb(0x30356A), rgb(0x161838), rgb(0x0B0C1C)], from: CGPoint(x: 0, y: body.maxY), to: CGPoint(x: 0, y: body.minY))
    let glow = CGGradient(colorsSpace: CGColorSpace(name: CGColorSpace.sRGB),
                          colors: [rgb(0x8A5CFF, 0.55), rgb(0x8A5CFF, 0)] as CFArray, locations: [0, 1])!
    ctx.drawRadialGradient(glow, startCenter: CGPoint(x: body.midX, y: body.minY + 230 * u), startRadius: 0,
                           endCenter: CGPoint(x: body.midX, y: body.minY + 230 * u), endRadius: 520 * u, options: [])
    linear(ctx, [rgb(0xFFFFFF, 0.13), rgb(0xFFFFFF, 0)], from: CGPoint(x: 0, y: body.maxY), to: CGPoint(x: 0, y: body.maxY - 380 * u))
    ctx.restoreGState()

    // Hairline rim.
    ctx.addPath(shape)
    ctx.setStrokeColor(rgb(0xFFFFFF, 0.12))
    ctx.setLineWidth(3 * u)
    ctx.strokePath()

    // Faders.
    let channels: [(x: CGFloat, level: CGFloat, low: UInt32, high: UInt32)] = [
        (0.29, 0.36, 0xFF4F7B, 0xFF8A6B), // coral
        (0.50, 0.74, 0xFF9F1C, 0xFFD45C), // amber
        (0.71, 0.54, 0x18C8E8, 0x4BE8C2), // teal
    ]
    let trackBottom = body.minY + 175 * u
    let trackTop = body.maxY - 175 * u
    let trackW = 40 * u
    for ch in channels {
        let cx = body.minX + body.width * ch.x
        let groove = CGRect(x: cx - trackW / 2, y: trackBottom, width: trackW, height: trackTop - trackBottom)
        let groovePath = CGPath(roundedRect: groove, cornerWidth: trackW / 2, cornerHeight: trackW / 2, transform: nil)
        ctx.addPath(groovePath)
        ctx.setFillColor(rgb(0x000000, 0.45))
        ctx.fillPath()
        ctx.addPath(groovePath)
        ctx.setStrokeColor(rgb(0xFFFFFF, 0.07))
        ctx.setLineWidth(2 * u)
        ctx.strokePath()

        // Lit level with a soft glow.
        let knobY = trackBottom + (trackTop - trackBottom) * ch.level
        let level = CGRect(x: groove.minX, y: trackBottom, width: trackW, height: knobY - trackBottom)
        let levelPath = CGPath(roundedRect: level, cornerWidth: trackW / 2, cornerHeight: trackW / 2, transform: nil)
        ctx.saveGState()
        ctx.setShadow(offset: .zero, blur: 46 * u, color: rgb(ch.low, 0.9))
        ctx.addPath(levelPath)
        ctx.setFillColor(rgb(ch.low))
        ctx.fillPath()
        ctx.restoreGState()
        ctx.saveGState()
        ctx.addPath(levelPath)
        ctx.clip()
        linear(ctx, [rgb(ch.low), rgb(ch.high)], from: CGPoint(x: 0, y: trackBottom), to: CGPoint(x: 0, y: knobY))
        ctx.restoreGState()

        // Knob: a glossy light cap with a coloured index line.
        let knobW = 150 * u, knobH = 84 * u
        let knob = CGRect(x: cx - knobW / 2, y: knobY - knobH / 2, width: knobW, height: knobH)
        let knobPath = CGPath(roundedRect: knob, cornerWidth: 30 * u, cornerHeight: 30 * u, transform: nil)
        ctx.saveGState()
        ctx.setShadow(offset: CGSize(width: 0, height: -12 * u), blur: 26 * u, color: rgb(0x000000, 0.55))
        ctx.addPath(knobPath)
        ctx.setFillColor(rgb(0xE9EBF3))
        ctx.fillPath()
        ctx.restoreGState()
        ctx.saveGState()
        ctx.addPath(knobPath)
        ctx.clip()
        linear(ctx, [rgb(0xFFFFFF), rgb(0xD2D6E4)], from: CGPoint(x: 0, y: knob.maxY), to: CGPoint(x: 0, y: knob.minY))
        ctx.restoreGState()
        ctx.addPath(CGPath(roundedRect: knob.insetBy(dx: 1.5 * u, dy: 1.5 * u), cornerWidth: 29 * u, cornerHeight: 29 * u, transform: nil))
        ctx.setStrokeColor(rgb(0xFFFFFF, 0.9))
        ctx.setLineWidth(3 * u)
        ctx.strokePath()
        let index = CGRect(x: cx - knobW * 0.28, y: knob.midY - 6 * u, width: knobW * 0.56, height: 12 * u)
        ctx.addPath(CGPath(roundedRect: index, cornerWidth: 6 * u, cornerHeight: 6 * u, transform: nil))
        ctx.setFillColor(rgb(ch.low))
        ctx.fillPath()
    }

    NSGraphicsContext.restoreGraphicsState()
    return rep
}

func png(_ rep: NSBitmapImageRep) -> Data { rep.representation(using: .png, properties: [:])! }

let iconset = outDir.appendingPathComponent("AppIcon.iconset")
try? FileManager.default.removeItem(at: iconset)
try FileManager.default.createDirectory(at: iconset, withIntermediateDirectories: true)
for base in [16, 32, 128, 256, 512] {
    try png(render(size: base)).write(to: iconset.appendingPathComponent("icon_\(base)x\(base).png"))
    try png(render(size: base * 2)).write(to: iconset.appendingPathComponent("icon_\(base)x\(base)@2x.png"))
}
try png(render(size: 512)).write(to: outDir.appendingPathComponent("icon-512.png"))

let iconutil = Process()
iconutil.executableURL = URL(fileURLWithPath: "/usr/bin/iconutil")
iconutil.arguments = ["-c", "icns", iconset.path, "-o", outDir.appendingPathComponent("AppIcon.icns").path]
try iconutil.run()
iconutil.waitUntilExit()
try? FileManager.default.removeItem(at: iconset)
print("wrote \(outDir.path)/AppIcon.icns and icon-512.png")
