// The offscreen capture draws a PAGE, per tab and per appearance.
//
// `tools/capture_ui.sh` is antiknob's declared GOH_CAPTURE, and goh's
// pre-push check judges its PNGs for edge ink. These tests hold the same
// claim one level down, in memory, so a capture that goes blank or stops
// following the appearance is red here before any push: every frame carries
// edge ink spread over its content box (the measure goh's `_capture_ink.py`
// uses), light and dark of one tab differ, and no two tabs are the same
// picture. Nothing is written to disk.
//
// Two holes the first capture had are held shut here too: the selected
// tab's label (drawn by a Liquid Glass layer `cacheDisplay` never composited)
// carries text ink in every frame, and the menu-bar menu is drawn at all.

import AppKit
import Testing

@testable import AntiknobUI

/// Edge ink, as goh's `_capture_ink.py` measures it: a sample is ink when a
/// channel steps by more than 24 to the pixel right of it or below it; the
/// ink must reach at least 2 rows and 2 columns of a 16x16 grid over the
/// content box (5%..90% of the height), and 0.05% of the samples.
private struct Ink {
    let pct: Double
    let rows: Int
    let cols: Int
    var isPage: Bool { pct >= 0.05 && rows >= 2 && cols >= 2 }
}

/// The frame as premultiplied RGBA bytes, alpha composited onto black as
/// goh's loader does, read straight from memory rather than per-pixel NSColor.
private struct Pixels: Equatable {
    let w: Int
    let h: Int
    let px: [UInt8]

    /// Whether a channel steps by more than 24 to the pixel right of this one
    /// or below it. Written flat: it runs millions of times unoptimised.
    func isEdge(_ x: Int, _ y: Int) -> Bool {
        px.withUnsafeBufferPointer { p in
            var i = (y * w + x) * 4
            let end = i + 3, below = w * 4
            while i < end {
                let here = Int16(p[i])
                let right = here - Int16(p[i + 4]), down = here - Int16(p[i + below])
                if right > 24 || right < -24 || down > 24 || down < -24 { return true }
                i += 1
            }
            return false
        }
    }
}

private func pixels(_ rep: NSBitmapImageRep) -> Pixels {
    let w = rep.pixelsWide, h = rep.pixelsHigh
    var px = [UInt8](repeating: 0, count: w * h * 4)
    if let cg = rep.cgImage {
        px.withUnsafeMutableBytes { buf in
            let ctx = CGContext(
                data: buf.baseAddress, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
                space: CGColorSpaceCreateDeviceRGB(),
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
            )
            ctx?.draw(cg, in: CGRect(x: 0, y: 0, width: w, height: h))
        }
    }
    return Pixels(w: w, h: h, px: px)
}

private func ink(_ frame: Pixels) -> Ink {
    let w = frame.w, h = frame.h
    let y0 = Int(Double(h) * 0.05), y1 = min(Int(Double(h) * 0.90), h - 1)
    let x1 = w - 1
    var rows = Set<Int>(), cols = Set<Int>()
    var edges = 0, samples = 0
    for y in stride(from: y0, to: y1, by: 2) {
        for x in stride(from: 0, to: x1, by: 2) {
            samples += 1
            if frame.isEdge(x, y) {
                edges += 1
                cols.insert(x * 16 / max(x1, 1))
                rows.insert((y - y0) * 16 / max(y1 - y0, 1))
            }
        }
    }
    return Ink(pct: Double(edges) / Double(max(samples, 1)) * 100, rows: rows.count, cols: cols.count)
}

/// Edge samples inside `box` (pixels, top-left origin), at full resolution:
/// the steps of more than 24 to the right or below that text strokes make.
private func edges(_ frame: Pixels, in box: CGRect) -> Int {
    let w = frame.w
    let x0 = max(Int(box.minX), 0), x1 = min(Int(box.maxX), w - 1)
    let y0 = max(Int(box.minY), 0), y1 = min(Int(box.maxY), frame.h - 1)
    var count = 0
    for y in y0..<max(y1, y0) {
        for x in x0..<max(x1, x0) where frame.isEdge(x, y) {
            count += 1
        }
    }
    return count
}

/// Where the selected tab's label sits: the middle half of its slot in the
/// tab strip, rows 30%..70% of the strip's height. Each label is centred in
/// its segment and the segments are close to equal, so this box holds the
/// label's strokes and none of the selection pill's edges.
private func selectedLabelBox(_ frame: UICapture.Frame) -> CGRect? {
    guard let strip = frame.tabStrip else { return nil }
    let slot = strip.width / CGFloat(TabSelection.allCases.count)
    return CGRect(
        x: strip.minX + slot * (CGFloat(frame.selectedTab) + 0.25),
        y: strip.minY + strip.height * 0.3,
        width: slot * 0.5,
        height: strip.height * 0.4
    )
}

/// Drawn and read into memory once for the whole suite.
@MainActor
private let drawn = UICapture.frames().map { ($0, pixels($0.image)) }

@MainActor
private let drawnMenus = UICapture.menuFrames().map { ($0, pixels($0.image)) }

@MainActor
@Suite("Offscreen capture")
struct UICaptureTests {
    @Test("every tab draws in light and in dark")
    func everyTabInBothAppearances() {
        let names = Set(drawn.map(\.0.name))
        let wanted = Set(UICapture.appearances.flatMap { look in
            TabSelection.allCases.map { "settings-\(UICapture.tabName($0))-\(look.name)" }
        })
        #expect(names == wanted)
    }

    @Test("each frame is a page, not a blank")
    func everyFrameCarriesSpreadInk() {
        for (frame, image) in drawn {
            let measured = ink(image)
            #expect(measured.isPage, "\(frame.name): \(measured)")
        }
    }

    @Test("light and dark differ, and no two tabs are one picture")
    func framesDiffer() {
        for (n, one) in drawn.enumerated() {
            for other in drawn[(n + 1)...] where one.1 == other.1 {
                Issue.record("\(one.0.name) and \(other.0.name) are the same picture")
            }
        }
    }

    @Test("the selected tab's label carries text ink in every frame")
    func selectedTabLabelIsDrawn() {
        for (frame, image) in drawn {
            guard let box = selectedLabelBox(frame) else {
                Issue.record("\(frame.name): no tab strip found")
                continue
            }
            // An unselected label's box measures 400..650; the selected one
            // measured 0 in every frame when the capture used cacheDisplay.
            let ink = edges(image, in: box)
            #expect(ink >= 40, "\(frame.name): \(ink) edge samples where the selected label sits")
        }
    }

    @Test("the menu-bar menu draws in light and in dark, and is a page")
    func menuIsDrawn() {
        #expect(Set(drawnMenus.map(\.0.name)) == Set(UICapture.appearances.map { "menu-\($0.name)" }))
        for (frame, image) in drawnMenus {
            let measured = ink(image)
            #expect(measured.isPage, "\(frame.name): \(measured)")
        }
    }

    @Test("--capture is opt-in and needs a directory")
    func argumentParsing() {
        #expect(UICapture.runIfRequested(["Antiknob"]) == nil)
        #expect(UICapture.runIfRequested(["Antiknob", "--capture"]) == 2)
    }
}
