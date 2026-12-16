// UICapture.swift — the settings window, drawn OFFSCREEN into PNGs.
//
// WHY. A lane that needed to look at this window had `screencapture`, which
// without the Screen Recording permission returns black frames that say
// nothing (goh GOH.CAPTUREDECLARED). So the window draws itself: each tab of
// `SettingsRoot`, in light and in dark, hosted in a window that is never
// ordered on screen and composited by `LayerSnapshot` (Core Animation's own
// renderer, in-process), plus the menu-bar menu (`MenuCapture.swift`). No
// permission, no desktop, no daemon.
//
// FIXTURE STATE ONLY. Every frame is drawn over `ConfigStore(inMemory:)`,
// whose daemon is `OfflineRPC`: nothing here loads, polls or writes the
// owner's `host.json`, and nothing reaches a real knob. `ConfigStore.shared`
// is never touched -- touching it loads the real config and starts polling.
//
// `cacheDisplay`, the first path, dropped the selected tab's label in every
// frame: Liquid Glass colours it with a layer filter only the compositor
// applies (LayerSnapshot.swift says why that path, not `render(in:)`).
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
        /// The tab strip's box in the image's pixels, top-left origin; nil
        /// for a frame without one (the menu).
        var tabStrip: CGRect?
        /// Which segment of the strip is selected.
        var selectedTab = 0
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
                if let shot = render(view, appearance: look.appearance, reading: { store.commandReads > 0 }) {
                    out.append(Frame(
                        name: "settings-\(tabName(tab))-\(look.name)", image: shot.image,
                        tabStrip: shot.tabStrip, selectedTab: TabSelection.allCases.firstIndex(of: tab) ?? 0
                    ))
                }
            }
        }
        return out
    }

    /// Draws `view` into a bitmap without putting anything on screen, and
    /// says where the tab strip landed in it.
    ///
    /// The window is a real titled one, never ordered in: SwiftUI lays out
    /// and draws controls only inside a window, and the tab strip lives in
    /// the title bar, so a borderless host squeezed it into truncated
    /// labels. The picture is of the window's whole layer tree, title bar
    /// included, so it is the window a user sees.
    /// `chrome` false hosts `view` in a borderless window of `content` size:
    /// the menu, which has no title bar.
    static func render(
        _ view: some View, appearance name: NSAppearance.Name, content: NSSize = size, chrome: Bool = true,
        reading: () -> Bool = { false }
    ) -> (image: NSBitmapImageRep, tabStrip: CGRect?)? {
        let appearance = NSAppearance(named: name)
        let window = NSWindow(
            contentRect: NSRect(origin: .zero, size: content),
            styleMask: chrome ? [.titled, .closable, .miniaturizable, .resizable] : [.borderless],
            backing: .buffered,
            defer: true
        )
        window.isReleasedWhenClosed = false
        window.appearance = appearance
        window.title = "Antiknob Settings"
        // The snapshot takes the layer tree before the first commit.
        guard let snapshot = LayerSnapshot(window: window) else { return nil }
        window.contentView = NSHostingView(rootView: view)
        guard let frameView = window.contentView?.superview else { return nil }
        // SwiftUI commits its first layout, and starts whatever an `onAppear`
        // asks for, in turns of the run loop: take turns until one has nothing
        // to do, let a read it started answer, and take the turns that draws.
        // A read that stays silent for 0.3 s is photographed as it is, still
        // reading; under a test, whose caller holds the main queue, it is.
        frameView.layoutSubtreeIfNeeded()
        func drain() { while CFRunLoopRunInMode(.defaultMode, 0, true) == .handledSource {} }
        drain()
        while reading(), CFRunLoopRunInMode(.defaultMode, 0.3, true) == .handledSource {}
        drain()
        frameView.layoutSubtreeIfNeeded()
        frameView.displayIfNeeded()
        guard let rep = snapshot.image() else { return nil }
        let strip = tabStrip(in: frameView, scale: window.backingScaleFactor)
        window.close()
        return (rep, strip)
    }

    /// The window's tab strip -- the toolbar's segmented control -- in the
    /// frame view's pixels, top-left origin.
    static func tabStrip(in frameView: NSView, scale: CGFloat) -> CGRect? {
        func find(_ view: NSView) -> NSSegmentedControl? {
            if let control = view as? NSSegmentedControl { return control }
            return view.subviews.lazy.compactMap(find).first
        }
        guard let control = find(frameView) else { return nil }
        let box = control.convert(control.bounds, to: frameView)
        return CGRect(
            x: box.minX * scale, y: (frameView.bounds.height - box.maxY) * scale,
            width: box.width * scale, height: box.height * scale
        )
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
            let frames = frames() + menuFrames()
            guard frames.count == appearances.count * (TabSelection.allCases.count + 1) else {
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
