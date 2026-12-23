// Models.swift — Core data models and serialization for Antiknob.
// Matches the host config schema and vk01-anticater vocabulary.

import AppKit
import Foundation

// MARK: - Enums & Gestures

enum AuxKey: String, Codable, CaseIterable, Hashable, Sendable {
    case volumeUp
    case volumeDown
    case mute
    case playPause
    case next
    case previous
    case brightnessUp
    case brightnessDown
    case brightnessUpExternal
    case brightnessDownExternal

    var unified: AuxKey {
        switch self {
        case .brightnessUpExternal: return .brightnessUp
        case .brightnessDownExternal: return .brightnessDown
        default: return self
        }
    }
}

let auxTitles: [AuxKey: String] = [
    .volumeUp: "Volume Up",
    .volumeDown: "Volume Down",
    .mute: "Mute",
    .playPause: "Play / Pause",
    .next: "Next Track",
    .previous: "Previous Track",
    .brightnessUp: "Brightness Up",
    .brightnessDown: "Brightness Down"
]

enum MouseButton: String, Codable, CaseIterable, Hashable, Sendable {
    case left
    case right
    case middle
}

// MARK: - Key Chords & Sequences

struct KeyChordSpec: Codable, Equatable, Hashable, Sendable {
    var key: UInt16
    var mods: [String]
    var label: String?

    enum CodingKeys: String, CodingKey { case key, mods, label }

    var display: String {
        var s = ""
        if mods.contains("ctrl") { s += "⌃" }
        if mods.contains("opt") || mods.contains("alt") { s += "⌥" }
        if mods.contains("shift") { s += "⇧" }
        if mods.contains("cmd") { s += "⌘" }
        let k = label ?? specialKeyNames[key] ?? fallbackKeyNames[key] ?? "key \(key)"
        return s + k
    }
}

struct SeqStep: Codable, Equatable, Hashable, Sendable {
    var key: UInt16?
    var mods: [String]?
    var label: String?
    var delayMs: Int?

    enum CodingKeys: String, CodingKey {
        case key, mods, label
        // `delay_ms`, not `delayMs`. `SeqStep` on the daemon side declares no
        // `rename_all`, so its field really is snake_case. Writing `delayMs`
        // here did not fail -- serde ignored the unknown key -- it silently
        // read the delay back as nil, so every inter-step pause the user set
        // in this app was dropped on the way to the device. The daemon reads
        // the old spelling now, as an alias.
        case delay_ms
        // DECODE ONLY, and that is the point: a config written by an older
        // build of this app carries `delayMs`, and somebody set those pauses
        // on purpose. Keeping the case means those files still load; nothing
        // ever encodes it.
        case delayMs
    }

    init(key: UInt16? = nil, mods: [String]? = nil, label: String? = nil, delayMs: Int? = nil) {
        self.key = key
        self.mods = mods
        self.label = label
        self.delayMs = delayMs
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        key = try c.decodeIfPresent(UInt16.self, forKey: .key)
        mods = try c.value([String].self, .mods)
        label = try c.value(String.self, .label)
        delayMs = try c.optional(UInt64.self, .delayMs, .delay_ms).map(Int.init(clamping:))
    }

    func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(key, forKey: .key)
        try c.encodeIfPresent(mods, forKey: .mods)
        try c.encodeIfPresent(label, forKey: .label)
        try c.encodeIfPresent(delayMs, forKey: .delay_ms)
    }
}

// MARK: - Actions

enum Action: Codable, Equatable, Hashable, Sendable {
    case none
    case scroll(lines: Int32?)
    case keyChord(key: UInt16, mods: [String], label: String?)
    case sequence(steps: [SeqStep])
    case aux(key: AuxKey)
    case mouseClick(button: MouseButton)
    case launchApp(bundleId: String)
    case openURL(url: String)
    case openPath(path: String)
    case quitApp(bundleId: String, force: Bool?)
    case hotkeySwitch(first: KeyChordSpec?, second: KeyChordSpec?)

    enum CodingKeys: String, CodingKey {
        case type, lines, key, mods, label, steps, button, bundleId, bundle_id
        case url, path, force, first, second
    }

    // Decoding and encoding are each two switches, not one over eleven cases:
    // one for the actions that act on the knob's own input (scroll, chords,
    // sequences, media, clicks) and one for those that act on a target (apps,
    // URLs, paths, the layer-switch hotkey), which is also how the daemon's
    // `HostAction` reads. The wire spelling is unchanged, and the parity gate
    // (tools/check_swift_rust_model_parity.py) reads `encode(to:)` together
    // with its `encode...(into:)` helpers.

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        let t = try c.decode(String.self, forKey: .type)
        if t == "none" {
            self = .none
        } else if let action = try Action.decodeInput(t, c) {
            self = action
        } else if let action = try Action.decodeTarget(t, c) {
            self = action
        } else {
            throw DecodingError.dataCorruptedError(
                forKey: .type, in: c, debugDescription: "unknown action \"\(t)\""
            )
        }
    }

    /// scroll, keyChord, sequence, aux, mouseClick. nil for any other type.
    private static func decodeInput(
        _ t: String,
        _ c: KeyedDecodingContainer<CodingKeys>
    ) throws -> Action? {
        switch t {
        case "scroll":
            return .scroll(lines: try c.optional(Int32.self, .lines))
        case "keyChord":
            let k = try c.decode(UInt16.self, forKey: .key)
            let m = try c.value([String].self, .mods) ?? []
            let lbl = try c.value(String.self, .label)
            return .keyChord(key: k, mods: m, label: lbl)
        case "sequence":
            return .sequence(steps: try c.value([SeqStep].self, .steps) ?? [])
        case "aux":
            let k = try c.decode(AuxKey.self, forKey: .key)
            return .aux(key: k.unified)
        case "mouseClick":
            let b = try c.decode(MouseButton.self, forKey: .button)
            return .mouseClick(button: b)
        default:
            return nil
        }
    }

    /// launchApp, openURL, openPath, quitApp, hotkeySwitch. nil for any other type.
    private static func decodeTarget(
        _ t: String,
        _ c: KeyedDecodingContainer<CodingKeys>
    ) throws -> Action? {
        switch t {
        case "launchApp":
            return .launchApp(bundleId: try bundleId(c))
        case "openURL", "openUrl":
            return .openURL(url: try c.decode(String.self, forKey: .url))
        case "openPath":
            return .openPath(path: try c.decode(String.self, forKey: .path))
        case "quitApp":
            return .quitApp(bundleId: try bundleId(c), force: try c.value(Bool.self, .force))
        case "hotkeySwitch":
            let first = try c.optional(KeyChordSpec.self, .first)
            return .hotkeySwitch(first: first, second: try c.optional(KeyChordSpec.self, .second))
        default:
            return nil
        }
    }

    /// Either spelling of the bundle id, camelCase first.
    private static func bundleId(_ c: KeyedDecodingContainer<CodingKeys>) throws -> String {
        try c.value(String.self, .bundleId) ?? c.decode(String.self, forKey: .bundle_id)
    }

    func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .none, .scroll, .keyChord, .sequence, .aux, .mouseClick:
            try encodeInput(into: &c)
        case .launchApp, .openURL, .openPath, .quitApp, .hotkeySwitch:
            try encodeTarget(into: &c)
        }
    }

    private func encodeInput(into c: inout KeyedEncodingContainer<CodingKeys>) throws {
        switch self {
        case .none:
            try c.encode("none", forKey: .type)
        case .scroll(let lines):
            try c.encode("scroll", forKey: .type)
            try c.encodeIfPresent(lines, forKey: .lines)
        case .keyChord(let key, let mods, let label):
            try c.encode("keyChord", forKey: .type)
            try c.encode(key, forKey: .key)
            try c.encode(mods, forKey: .mods)
            try c.encodeIfPresent(label, forKey: .label)
        case .sequence(let steps):
            try c.encode("sequence", forKey: .type)
            try c.encode(steps, forKey: .steps)
        case .aux(let key):
            try c.encode("aux", forKey: .type)
            try c.encode(key.unified, forKey: .key)
        case .mouseClick(let button):
            try c.encode("mouseClick", forKey: .type)
            try c.encode(button, forKey: .button)
        case .launchApp, .openURL, .openPath, .quitApp, .hotkeySwitch:
            break  // `encode(to:)` sends these to `encodeTarget`
        }
    }

    private func encodeTarget(into c: inout KeyedEncodingContainer<CodingKeys>) throws {
        switch self {
        case .launchApp(let bundleId):
            try c.encode("launchApp", forKey: .type)
            // snake_case on the wire. The daemon's `HostAction` declares
            // `#[serde(tag = "type", rename_all = "camelCase")]`, and that
            // renames the VARIANTS; renaming a struct variant's FIELDS needs
            // `rename_all_fields`, which it does not have. So the field stays
            // `bundle_id`, and this app used to write `bundleId`, which made
            // the WHOLE host.json undecodable for the daemon. It reads that
            // spelling now, as an alias, for the files that still hold it.
            try c.encode(bundleId, forKey: .bundle_id)
        case .openURL(let url):
            try c.encode("openUrl", forKey: .type)
            try c.encode(url, forKey: .url)
        case .openPath(let path):
            try c.encode("openPath", forKey: .type)
            try c.encode(path, forKey: .path)
        case .quitApp(let bundleId, let force):
            try c.encode("quitApp", forKey: .type)
            try c.encode(bundleId, forKey: .bundle_id)
            try c.encodeIfPresent(force, forKey: .force)
        case .hotkeySwitch(let first, let second):
            try c.encode("hotkeySwitch", forKey: .type)
            try c.encodeIfPresent(first, forKey: .first)
            try c.encodeIfPresent(second, forKey: .second)
        case .none, .scroll, .keyChord, .sequence, .aux, .mouseClick:
            break  // `encode(to:)` sends these to `encodeInput`
        }
    }
}

// MARK: - Layer and Config

struct LayerConfig: Codable, Equatable, Hashable, Sendable {
    var name: String
    var twistL: Action?
    var twistR: Action?
    var holdTwistL: Action?
    var holdTwistR: Action?
    var press: Action?
    /// Backlight mode the knob wears while this layer is active, by wire
    /// name. `nil` means "leave the light alone", which is what every layer
    /// written before this field existed loads as.
    ///
    /// The firmware stores modes per DEVICE layer and knows nothing about
    /// host layers, so this only means anything because the daemon writes it
    /// on every switch -- see `host::led_sync` on the Rust side.
    var led: String?
    /// The daemon's alternative binding sets for this layer. Preserved and
    /// not edited here -- see `LayerVariant`.
    var variants: [LayerVariant] = []

    enum CodingKeys: String, CodingKey {
        case name
        case twistL, twist_l
        case twistR, twist_r
        case holdTwistL, hold_twist_l
        case holdTwistR, hold_twist_r
        case press
        case led
        case variants
    }

    init(name: String, twistL: Action? = nil, twistR: Action? = nil,
         holdTwistL: Action? = nil, holdTwistR: Action? = nil, press: Action? = nil,
         led: String? = nil, variants: [LayerVariant] = []) {
        self.name = name
        self.twistL = twistL
        self.twistR = twistR
        self.holdTwistL = holdTwistL
        self.holdTwistR = holdTwistR
        self.press = press
        self.led = led
        self.variants = variants
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        name = try c.decode(String.self, forKey: .name)
        twistL = try c.value(Action.self, .twistL, .twist_l)
        twistR = try c.value(Action.self, .twistR, .twist_r)
        holdTwistL = try c.value(Action.self, .holdTwistL, .hold_twist_l)
        holdTwistR = try c.value(Action.self, .holdTwistR, .hold_twist_r)
        press = try c.value(Action.self, .press)
        led = try c.optional(String.self, .led)
        variants = try c.value([LayerVariant].self, .variants) ?? []
    }

    func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(name, forKey: .name)
        try c.encode(twistL ?? .none, forKey: .twistL)
        try c.encode(twistR ?? .none, forKey: .twistR)
        try c.encode(holdTwistL ?? .none, forKey: .holdTwistL)
        try c.encode(holdTwistR ?? .none, forKey: .holdTwistR)
        try c.encode(press ?? .none, forKey: .press)
        // Encoded only when set. The Rust side skips a `None` too, so a
        // layer that names no mode round-trips as one rather than gaining a
        // null nobody chose.
        try c.encodeIfPresent(led, forKey: .led)
        // Only when there are any, matching `skip_serializing_if =
        // "Vec::is_empty"` on the daemon's `HostLayer::variants`. Writing an
        // empty array would be noise the daemon then has to tolerate.
        if !variants.isEmpty {
            try c.encode(variants, forKey: .variants)
        }
    }

    subscript(g: Gesture) -> Action? {
        get {
            switch g {
            case .twistL: return twistL
            case .twistR: return twistR
            case .holdTwistL: return holdTwistL
            case .holdTwistR: return holdTwistR
            case .press: return press
            }
        }
        set {
            switch g {
            case .twistL: twistL = newValue
            case .twistR: twistR = newValue
            case .holdTwistL: holdTwistL = newValue
            case .holdTwistR: holdTwistR = newValue
            case .press: press = newValue
            }
        }
    }
}

struct Config: Codable, Equatable, Sendable {
    var layers: [LayerConfig]
    var doubleTapSwitch: Bool
    var doubleTapWindow: Double
    var layerHotkey: KeyChordSpec?
    var layerHotkeyBack: KeyChordSpec?
    var scrollLinesPerDetent: Int32
    var boundDeviceLayers: [Int]

    var doubleTapEnabled: Bool {
        get { doubleTapSwitch }
        set { doubleTapSwitch = newValue }
    }

    var tapWindow: Double {
        get { doubleTapWindow }
        set { doubleTapWindow = newValue }
    }

    var defaultScrollLines: Int32 { scrollLinesPerDetent }

    enum CodingKeys: String, CodingKey {
        case layers
        case doubleTapSwitch, double_tap_switch
        case doubleTapWindow, double_tap_window
        case layerHotkey, layer_hotkey
        case layerHotkeyBack, layer_hotkey_back
        case scrollLinesPerDetent, scroll_lines_per_detent
        case boundDeviceLayers, bound_device_layers, boundDeviceLayer
    }

    init(layers: [LayerConfig] = [], doubleTapSwitch: Bool = true, doubleTapWindow: Double = 0.25,
         layerHotkey: KeyChordSpec? = nil, layerHotkeyBack: KeyChordSpec? = nil,
         scrollLinesPerDetent: Int32 = 3, boundDeviceLayers: [Int] = []) {
        self.layers = layers
        self.doubleTapSwitch = doubleTapSwitch
        self.doubleTapWindow = doubleTapWindow
        self.layerHotkey = layerHotkey
        self.layerHotkeyBack = layerHotkeyBack
        self.scrollLinesPerDetent = scrollLinesPerDetent
        self.boundDeviceLayers = boundDeviceLayers
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        layers = try c.decode([LayerConfig].self, forKey: .layers)
        doubleTapSwitch = try c.value(Bool.self, .doubleTapSwitch, .double_tap_switch) ?? true
        doubleTapWindow = try c.value(Double.self, .doubleTapWindow, .double_tap_window) ?? 0.25
        layerHotkey = try c.optional(KeyChordSpec.self, .layerHotkey, .layer_hotkey)
        layerHotkeyBack = try c.optional(KeyChordSpec.self, .layerHotkeyBack, .layer_hotkey_back)
        scrollLinesPerDetent = try c.value(Int32.self, .scrollLinesPerDetent, .scroll_lines_per_detent) ?? 3
        if let bound = try c.value([UInt8].self, .boundDeviceLayers, .bound_device_layers) {
            boundDeviceLayers = bound.map(Int.init)
        } else {
            // The retired key, which the daemon folds into the list the same
            // way (`migrate_bound_layer_key`).
            boundDeviceLayers = (try? c.decode(UInt8.self, forKey: .boundDeviceLayer)).map { [Int($0)] } ?? []
        }
    }

    func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(layers, forKey: .layers)
        try c.encode(doubleTapSwitch, forKey: .doubleTapSwitch)
        try c.encode(doubleTapWindow, forKey: .doubleTapWindow)
        try c.encodeIfPresent(layerHotkey, forKey: .layerHotkey)
        try c.encodeIfPresent(layerHotkeyBack, forKey: .layerHotkeyBack)
        try c.encode(scrollLinesPerDetent, forKey: .scrollLinesPerDetent)
        try c.encode(boundDeviceLayers, forKey: .boundDeviceLayers)
    }

    static var defaultPOC: Config {
        Config(layers: [
            LayerConfig(name: "Navigate",
                        twistL: .scroll(lines: -3),
                        twistR: .scroll(lines: 3),
                        holdTwistL: .keyChord(key: 43, mods: ["cmd"], label: ","),
                        holdTwistR: .keyChord(key: 24, mods: ["cmd"], label: "="),
                        press: .keyChord(key: 126, mods: ["cmd"], label: "Up")),
            LayerConfig(name: "Media",
                        twistL: .aux(key: .volumeDown),
                        twistR: .aux(key: .volumeUp),
                        holdTwistL: .aux(key: .brightnessDown),
                        holdTwistR: .aux(key: .brightnessUp),
                        press: .aux(key: .mute))
        ])
    }
}

// MARK: - Key Labels

let knobKeys: Set<Int64> = [106, 64, 79, 80, 90]

let specialKeyNames: [UInt16: String] = [
    36: "⏎", 48: "Tab", 49: "Space", 51: "Delete", 53: "⎋", 76: "Enter",
    115: "Home", 116: "PageUp", 117: "Del", 119: "End", 121: "PageDown",
    123: "←", 124: "→", 125: "↓", 126: "↑",
    122: "F1", 120: "F2", 99: "F3", 118: "F4", 96: "F5", 97: "F6", 98: "F7",
    100: "F8", 101: "F9", 109: "F10", 103: "F11", 111: "F12", 105: "F13",
    107: "F14", 113: "F15", 106: "F16", 64: "F17", 79: "F18", 80: "F19", 90: "F20"
]

let fallbackKeyNames: [UInt16: String] = [
    29: "0", 18: "1", 19: "2", 20: "3", 21: "4",
    23: "5", 22: "6", 26: "7", 28: "8", 25: "9"
]

func keyLabel(_ e: NSEvent) -> String {
    if let s = specialKeyNames[e.keyCode] { return s }
    if let c = e.charactersIgnoringModifiers, !c.isEmpty { return c.uppercased() }
    return "key \(e.keyCode)"
}
