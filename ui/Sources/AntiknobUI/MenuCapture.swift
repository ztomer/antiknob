// MenuCapture.swift — the menu-bar extra's menu, drawn OFFSCREEN.
//
// The menu is `MenuBarView` behind `MenuBarExtra(.menu)`, which AppKit turns
// into an NSMenu. An NSMenu draws only in its own window while it tracks the
// mouse on screen, so the capture cannot photograph that window. What it CAN
// do is build the very NSMenu the app shows -- `NSHostingMenu` over the same
// `MenuBarView`, here over the fixture store -- and draw its items: every
// title, check, disabled state, separator and key equivalent is the menu's
// own. The row chrome (font, padding, background) is the capture's drawing,
// close to a system menu but not the system's; the frame's name says "menu".

import AppKit
import SwiftUI

extension UICapture {
    /// The menu-bar extra's menu in every appearance, over a fresh fixture
    /// store each time.
    static func menuFrames() -> [Frame] {
        appearances.compactMap { look in
            let store = ConfigStore(inMemory: fixtureConfig())
            let menu = NSHostingMenu(rootView: MenuBarView(store: store))
            menu.update()
            let picture = MenuPicture(rows: menu.items.map(MenuPicture.Row.init))
            let size = NSSize(width: max(menu.size.width, 240), height: picture.height)
            guard let shot = render(picture, appearance: look.appearance, content: size, chrome: false) else {
                return nil
            }
            return Frame(name: "menu-\(look.name)", image: shot.image)
        }
    }
}

/// An NSMenu's items, laid out as a menu draws them.
struct MenuPicture: View {
    struct Row: Hashable {
        let separator: Bool
        let title: String
        let checked: Bool
        let enabled: Bool
        let shortcut: String

        init(_ item: NSMenuItem) {
            separator = item.isSeparatorItem
            title = item.title
            checked = item.state == .on
            enabled = item.isEnabled
            shortcut = Self.shortcut(item)
        }

        /// The key equivalent as a menu prints it: modifier glyphs, then
        /// the key in capitals.
        static func shortcut(_ item: NSMenuItem) -> String {
            guard !item.keyEquivalent.isEmpty else { return "" }
            let mods = item.keyEquivalentModifierMask
            var out = ""
            if mods.contains(.control) { out += "⌃" }
            if mods.contains(.option) { out += "⌥" }
            if mods.contains(.shift) { out += "⇧" }
            if mods.contains(.command) { out += "⌘" }
            return out + item.keyEquivalent.uppercased()
        }
    }

    static let rowHeight: CGFloat = 22
    static let separatorHeight: CGFloat = 11
    static let inset: CGFloat = 6

    let rows: [Row]

    var height: CGFloat {
        rows.reduce(Self.inset * 2) { $0 + ($1.separator ? Self.separatorHeight : Self.rowHeight) }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(rows.enumerated()), id: \.offset) { _, row in
                if row.separator {
                    Divider()
                        .padding(.horizontal, 10)
                        .frame(height: Self.separatorHeight)
                } else {
                    item(row)
                }
            }
        }
        .padding(.vertical, Self.inset)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .background(Color(nsColor: .windowBackgroundColor))
    }

    private func item(_ row: Row) -> some View {
        HStack(spacing: 0) {
            Text(row.checked ? "✓" : "")
                .frame(width: 22)
            Text(row.title)
            Spacer(minLength: 24)
            Text(row.shortcut)
                .foregroundStyle(.secondary)
        }
        .font(.system(size: NSFont.systemFontSize))
        .foregroundStyle(row.enabled ? .primary : .secondary)
        .padding(.trailing, 14)
        .frame(height: Self.rowHeight)
    }
}
