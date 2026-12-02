// The offscreen capture draws a PAGE, per tab and per appearance.
//
// `tools/capture_ui.sh` is antiknob's declared GOH_CAPTURE, and goh's
// pre-push check judges its PNGs for edge ink. These tests hold the same
// claim one level down, in memory, so a capture that goes blank or stops
// following the appearance is red here before any push: every frame carries
// edge ink spread over its content box (the measure goh's `_capture_ink.py`
// uses), light and dark of one tab differ, and no two tabs are the same
// picture. Nothing is written to disk.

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
private struct Pixels {
    let w: Int
    let h: Int
    let px: [UInt8]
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

private func ink(_ rep: NSBitmapImageRep) -> Ink {
    let frame = pixels(rep)
    let w = frame.w, h = frame.h, px = frame.px
    let y0 = Int(Double(h) * 0.05), y1 = min(Int(Double(h) * 0.90), h - 1)
    let x1 = w - 1
    var rows = Set<Int>(), cols = Set<Int>()
    var edges = 0, samples = 0
    for y in stride(from: y0, to: y1, by: 2) {
        for x in stride(from: 0, to: x1, by: 2) {
            samples += 1
            let i = (y * w + x) * 4, r = i + 4, b = i + w * 4
            var step = 0
            for c in 0..<3 {
                step = max(step, abs(Int(px[i + c]) - Int(px[r + c])), abs(Int(px[i + c]) - Int(px[b + c])))
            }
            if step > 24 {
                edges += 1
                cols.insert(x * 16 / max(x1, 1))
                rows.insert((y - y0) * 16 / max(y1 - y0, 1))
            }
        }
    }
    return Ink(pct: Double(edges) / Double(max(samples, 1)) * 100, rows: rows.count, cols: cols.count)
}

/// Drawn once for the whole suite: each frame takes a run-loop turn.
@MainActor
private let drawn = UICapture.frames()

@MainActor
@Suite("Offscreen capture")
struct UICaptureTests {
    @Test("every tab draws in light and in dark")
    func everyTabInBothAppearances() {
        let names = Set(drawn.map(\.name))
        let wanted = Set(UICapture.appearances.flatMap { look in
            TabSelection.allCases.map { "settings-\(UICapture.tabName($0))-\(look.name)" }
        })
        #expect(names == wanted)
    }

    @Test("each frame is a page, not a blank")
    func everyFrameCarriesSpreadInk() {
        for frame in drawn {
            let measured = ink(frame.image)
            #expect(measured.isPage, "\(frame.name): \(measured)")
        }
    }

    @Test("light and dark differ, and no two tabs are one picture")
    func framesDiffer() {
        let frames = drawn
        let data = Dictionary(uniqueKeysWithValues: frames.map {
            ($0.name, $0.image.representation(using: .png, properties: [:]) ?? Data())
        })
        for tab in TabSelection.allCases.map(UICapture.tabName) {
            #expect(data["settings-\(tab)-light"] != data["settings-\(tab)-dark"],
                    "\(tab): light and dark photographed alike")
        }
        #expect(Set(data.values).count == frames.count, "two frames are the same picture")
    }

    @Test("--capture is opt-in and needs a directory")
    func argumentParsing() {
        #expect(UICapture.runIfRequested(["Antiknob"]) == nil)
        #expect(UICapture.runIfRequested(["Antiknob", "--capture"]) == 2)
    }
}
