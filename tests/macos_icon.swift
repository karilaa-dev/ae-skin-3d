// Ask the system for the installed application's icon, as Finder does.
// A corrupt small representation can have valid dimensions and alpha.
import AppKit

let icon = NSWorkspace.shared.icon(forFile: CommandLine.arguments[1])
for points in [16, 24, 32, 48, 64, 128] {
    for scale in [1, 2] {
        let pixels = points * scale
        let size = NSSize(width: CGFloat(points), height: CGFloat(points))
        let context = CGContext(data: nil, width: pixels, height: pixels, bitsPerComponent: 8,
                                bytesPerRow: pixels * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!,
                                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue |
                                            CGBitmapInfo.byteOrder32Big.rawValue)!
        context.scaleBy(x: CGFloat(scale), y: CGFloat(scale))
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: false)
        icon.size = size
        icon.draw(in: NSRect(origin: .zero, size: size))
        NSGraphicsContext.restoreGraphicsState()

        // Allow for rounded corners, padding and shadows applied by macOS.
        // Both the dark tile and the light figure have green as their strongest channel.
        let bytes = context.data!.assumingMemoryBound(to: UInt8.self)
        var green = 0
        var noise = 0
        for i in stride(from: 0, to: pixels * pixels * 4, by: 4) where bytes[i + 3] > 192 {
            let r = Int(bytes[i]), g = Int(bytes[i + 1]), b = Int(bytes[i + 2])
            if g > r + 12 && g > b + 4 { green += 1 }
            if max(r, b) > g + 35 { noise += 1 }
        }
        precondition(green > pixels * pixels / 4 && noise < pixels * pixels / 20,
                     "Unexpected app icon at \(points)pt @\(scale)x: \(green) green, \(noise) off-palette")
    }
}
