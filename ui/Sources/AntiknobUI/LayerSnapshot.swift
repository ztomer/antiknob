// LayerSnapshot.swift — a window's layer tree, composited offscreen.
//
// WHY NOT cacheDisplay. `cacheDisplay` asks each view to draw itself, and
// the Liquid Glass tab strip does not draw its selected label: that label is
// a layer whose colour comes from a `vibrantColorMatrix` filter only Core
// Animation's compositor applies. `CALayer.render(in:)` walks the layers but
// ignores filters too, so the label came out the pill's own colour (white on
// white, black on black) and the glass pill vanished altogether.
//
// HOW. `CARenderer` IS that compositor, run in-process into a Metal texture:
// filters, glass and blend modes come out as the window server would draw
// them. A layer tree only reaches a renderer through commits, and a layer
// already committed to the window's own context is never re-sent to a new
// one -- the renderer then draws nothing. So the window is created deferred
// (no context of its own), and its root layer is moved under the renderer
// BEFORE any content is set: every commit after that lands here.

import AppKit
import Metal
import QuartzCore

@MainActor
final class LayerSnapshot {
    private let renderer: CARenderer
    private let queue: any MTLCommandQueue
    private let device: any MTLDevice
    private let holder = CALayer()
    private let root: CALayer
    private let scale: CGFloat

    /// Takes over `window`'s layer tree. Call before the window gets any
    /// content, on a window made with `defer: true` and never ordered in.
    init?(window: NSWindow) {
        guard let frameView = window.contentView?.superview,
              let device = MTLCreateSystemDefaultDevice(),
              let queue = device.makeCommandQueue(),
              let target = Self.texture(device, width: 1, height: 1) else { return nil }
        frameView.wantsLayer = true
        guard let root = frameView.layer else { return nil }
        self.device = device
        self.queue = queue
        self.root = root
        scale = window.backingScaleFactor
        renderer = CARenderer(mtlTexture: target, options: [
            kCARendererMetalCommandQueue: queue,
            kCARendererColorSpace: CGColorSpace(name: CGColorSpace.sRGB) as Any
        ])
        root.removeFromSuperlayer()
        holder.anchorPoint = .zero
        holder.position = .zero
        holder.sublayerTransform = CATransform3DMakeScale(scale, scale, 1)
        holder.addSublayer(root)
        renderer.layer = holder
        CATransaction.flush()
    }

    private static func texture(_ device: any MTLDevice, width: Int, height: Int) -> (any MTLTexture)? {
        let desc = MTLTextureDescriptor.texture2DDescriptor(
            pixelFormat: .bgra8Unorm, width: width, height: height, mipmapped: false
        )
        desc.usage = [.renderTarget, .shaderRead]
        desc.storageMode = .shared
        return device.makeTexture(descriptor: desc)
    }

    /// The tree as it stands, at the window's backing scale.
    func image() -> NSBitmapImageRep? {
        let width = Int((root.bounds.width * scale).rounded())
        let height = Int((root.bounds.height * scale).rounded())
        guard width > 0, height > 0,
              let target = Self.texture(device, width: width, height: height) else { return nil }
        let pixels = CGRect(x: 0, y: 0, width: width, height: height)
        holder.bounds = pixels
        CATransaction.flush()
        renderer.setDestination(target)
        renderer.bounds = pixels
        renderer.beginFrame(atTime: CACurrentMediaTime(), timeStamp: nil)
        renderer.addUpdate(pixels)
        renderer.render()
        renderer.endFrame()
        guard let fence = queue.makeCommandBuffer() else { return nil }
        fence.commit()
        fence.waitUntilCompleted()
        return Self.bitmap(target, width: width, height: height)
    }

    /// The texture as a bitmap, rows turned over: Core Animation draws
    /// y-up, so the texture's first row is the window's bottom.
    private static func bitmap(_ texture: any MTLTexture, width: Int, height: Int) -> NSBitmapImageRep? {
        let row = width * 4
        var flipped = [UInt8](repeating: 0, count: row * height)
        flipped.withUnsafeMutableBytes { buf in
            guard let base = buf.baseAddress else { return }
            for y in 0..<height {
                texture.getBytes(
                    base + (height - 1 - y) * row, bytesPerRow: row,
                    from: MTLRegionMake2D(0, y, width, 1), mipmapLevel: 0
                )
            }
        }
        let info = CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedFirst.rawValue
                                | CGBitmapInfo.byteOrder32Little.rawValue)
        guard let space = CGColorSpace(name: CGColorSpace.sRGB),
              let provider = CGDataProvider(data: Data(flipped) as CFData),
              let image = CGImage(
                width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: row,
                space: space, bitmapInfo: info, provider: provider, decode: nil,
                shouldInterpolate: false, intent: .defaultIntent
              ) else { return nil }
        return NSBitmapImageRep(cgImage: image)
    }
}
