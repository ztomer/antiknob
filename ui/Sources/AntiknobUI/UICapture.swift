// UICapture.swift — the settings window, drawn OFFSCREEN into PNGs.
//
// WHY. A lane that needed to look at this window had `screencapture`, which
// without the Screen Recording permission returns black frames that say
// nothing (goh GOH.CAPTUREDECLARED). So the window draws itself: each tab of
// `SettingsRoot`, in light and in dark, hosted in a window that is never
// ordered on screen and bitmapped with `cacheDisplay`. No permission, no
// desktop, no daemon.
//
// FIXTURE STATE ONLY. Every frame is drawn over `ConfigStore(inMemory:)`,
// whose daemon is `OfflineRPC`: nothing here loads, polls or writes the
// owner's `host.json`, and nothing reaches a real knob. `ConfigStore.shared`
// is never touched -- touching it loads the real config and starts polling.
//
// NOT SHOWN: the selected tab's Liquid Glass pill draws its label through a
// layer `cacheDisplay` does not composite, so that one label is missing from
// every frame; the menu-bar extra is not drawn.
//
// `Antiknob --capture DIR` writes the frames; `tools/capture_ui.sh` runs it
// and is what `.gatesrc` declares as `GOH_CAPTURE`.

import AppKit
import SwiftUI

@MainActor
public enum UICapture {
    /// One drawn frame: its file stem and its pixels.
    struct Frame {
        let name: String
        let image: NSBitmapImageRep
    }

    /// The window's size at capture: its minimum content size plus room, so
    /// the layout is the one a user sees on first open.
    static let size = NSSize(width: 900, height: 640)

    static let appearances: [(name: String, appearance: NSAppearance.Name)] = [
        ("light", .aqua),
        ("dark", .darkAqua)
    ]

    static func tabName(_ tab: TabSelection) -> String {
        switch tab {
        case .general: "general"
        case .layers: "layers"
        case .hardware: "hardware"
        case .services: "services"
        }
    }

    /// The shipped two-layer starter config with a backlight mode on its
    /// Media layer, so no tab is photographed empty.
    static func fixtureConfig() -> Config {
        var config = Config.defaultPOC
        config.layers[1].led = "ripple"
        return config
    }

    /// Every tab in every appearance, each over a fresh in-memory store.
    static func frames() -> [Frame] {
        var out: [Frame] = []
        for look in appearances {
            for tab in TabSelection.allCases {
                let store = ConfigStore(inMemory: fixtureConfig())
                let view = SettingsRoot(store: store, tab: tab)
                if let image = render(view, appearance: look.appearance) {
                    out.append(Frame(name: "settings-\(tabName(tab))-\(look.name)", image: image))
                }
            }
        }
        return out
    }

    /// Draws `view` into a bitmap without putting anything on screen.
    ///
    /// The window is a real titled one, never ordered in: SwiftUI lays out
    /// and draws controls only inside a window, and the tab strip lives in
    /// the title bar, so a borderless host squeezed it into truncated
    /// labels. The bitmap is of the window's frame view, title bar
    /// included, so the picture is the window a user sees.
    static func render(_ view: some View, appearance name: NSAppearance.Name) -> NSBitmapImageRep? {
        let appearance = NSAppearance(named: name)
        let window = NSWindow(
            contentRect: NSRect(origin: .zero, size: size),
            styleMask: [.titled, .closable, .miniaturizable, .resizable],
            backing: .buffered,
            defer: false
        )
        window.isReleasedWhenClosed = false
        window.appearance = appearance
        window.title = "Antiknob Settings"
        window.contentView = NSHostingView(rootView: view)
        guard let frameView = window.contentView?.superview else { return nil }
        // A turn of the run loop lets SwiftUI commit its first layout, and
        // whatever an `onAppear` sets, before the bitmap is taken.
        frameView.layoutSubtreeIfNeeded()
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.3))
        frameView.layoutSubtreeIfNeeded()
        guard let rep = frameView.bitmapImageRepForCachingDisplay(in: frameView.bounds) else { return nil }
        frameView.cacheDisplay(in: frameView.bounds, to: rep)
        window.close()
        return rep
    }

    /// `Antiknob --capture DIR`: write every frame as `DIR/<name>.png` and
    /// return the exit status; nil when the arguments do not ask for it.
    public static func runIfRequested(_ arguments: [String]) -> Int32? {
        guard let flag = arguments.firstIndex(of: "--capture") else { return nil }
        guard flag + 1 < arguments.count else {
            FileHandle.standardError.write(Data("antiknob: --capture needs an output directory\n".utf8))
            return 2
        }
        let dir = URL(fileURLWithPath: arguments[flag + 1], isDirectory: true)
        _ = NSApplication.shared
        NSApp.setActivationPolicy(.prohibited)
        do {
            try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            let frames = frames()
            guard frames.count == appearances.count * TabSelection.allCases.count else {
                FileHandle.standardError.write(Data("antiknob: a frame failed to draw\n".utf8))
                return 1
            }
            for frame in frames {
                guard let png = frame.image.representation(using: .png, properties: [:]) else { return 1 }
                try png.write(to: dir.appendingPathComponent("\(frame.name).png"))
            }
        } catch {
            FileHandle.standardError.write(Data("antiknob: capture failed: \(error)\n".utf8))
            return 1
        }
        return 0
    }
}
