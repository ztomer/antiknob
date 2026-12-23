// A settings file that cannot be read, with the daemon stopped.
//
// The app showed its defaults and the next edit wrote them over the file,
// with no copy kept. These run the real store over the real client, in a
// home of their own: no socket is there, and `host.json` is planted.

import Foundation
import Testing

@testable import AntiknobUI

@Suite("Unreadable settings are never overwritten")
@MainActor
final class UnreadableSettingsTests {
    private let home = FileManager.default.temporaryDirectory
        .appendingPathComponent("antiknob-\(UUID().uuidString)", isDirectory: true)
    private var file: URL { home.appendingPathComponent(AppConstants.Socket.hostConfigSubpath) }

    init() throws {
        try FileManager.default.createDirectory(
            at: file.deletingLastPathComponent(), withIntermediateDirectories: true
        )
    }

    deinit {
        try? FileManager.default.removeItem(at: home)
    }

    private func plant(_ text: String) throws {
        try Data(text.utf8).write(to: file)
    }

    private func plantLayer(_ name: String) throws {
        try JSONEncoder().encode(Config(layers: [LayerConfig(name: name)])).write(to: file)
    }

    private func onDisk() -> String? {
        (try? Data(contentsOf: file)).map { String(bytes: $0, encoding: .utf8) ?? "" }
    }

    private func openStore() -> ConfigStore {
        ConfigStore(persistingThrough: SocketClient(home: home))
    }

    private func edit(_ store: ConfigStore) async {
        store.cfg.scrollLinesPerDetent = 9
        await store.lastWrite?.value
    }

    @Test("an edit leaves the file as it was", arguments: [
        #"{"layers": [{"name": "Mine", "#,
        #"{"layers": "none of these"}"#,
        "[]",
        ""
    ])
    func anEditLeavesTheFile(planted: String) async throws {
        try plant(planted)
        let store = openStore()
        await edit(store)
        #expect(onDisk() == planted)
        #expect(store.unreadableSettings?.contains("host.json") == true)
        #expect(store.lastSaved == nil, "the window said Saved")
    }

    @Test("a file this user may not read is left as it was, and says so")
    func noPermission() async throws {
        try plantLayer("Mine")
        let planted = onDisk()
        let files = FileManager.default
        try files.setAttributes([.posixPermissions: 0], ofItemAtPath: file.path)
        let store = openStore()
        await edit(store)
        try files.setAttributes([.posixPermissions: 0o600], ofItemAtPath: file.path)
        #expect(onDisk() == planted)
        #expect(store.unreadableSettings?.contains("permission") == true)
    }

    @Test("a link whose target is away is not replaced")
    func danglingLink() async throws {
        let away = home.appendingPathComponent("away.json").path
        try FileManager.default.createSymbolicLink(atPath: file.path, withDestinationPath: away)
        let store = openStore()
        await edit(store)
        #expect(try FileManager.default.destinationOfSymbolicLink(atPath: file.path) == away)
        #expect(store.unreadableSettings != nil)
    }

    @Test("a file damaged after it was loaded is not replaced either")
    func damagedWhileOpen() async throws {
        try plantLayer("Mine")
        let store = openStore()
        #expect(store.unreadableSettings == nil)
        try plant("{")
        await edit(store)
        #expect(onDisk() == "{")
        #expect(store.unreadableSettings != nil)
    }

    @Test("a repaired file is taken before the next edit is saved")
    func repaired() async throws {
        try plant("{")
        let store = openStore()
        await edit(store)
        try plantLayer("Mine")
        store.adoptSettingsIfChanged()
        #expect(store.unreadableSettings == nil)
        await edit(store)
        guard case .read(let saved) = SettingsFile(url: file).load() else {
            Issue.record("the edit left no settings behind")
            return
        }
        #expect(saved.layers.map(\.name) == ["Mine"])
        #expect(saved.scrollLinesPerDetent == 9)
    }

    @Test("with no file yet, an edit creates it")
    func noFileYet() async {
        let store = openStore()
        #expect(store.unreadableSettings == nil)
        await edit(store)
        #expect(SettingsFile(url: file).load() == .read(store.cfg))
        #expect(store.lastSaved != nil)
    }

    @Test("the daemon's settings end the notice when it comes up")
    func daemonComesUp() async {
        let rpc = FakeDaemonRPC()
        let store = ConfigStore(persistingThrough: rpc)
        store.unreadableSettings = "host.json is damaged."
        rpc.config = Config(layers: [LayerConfig(name: "Daemon")])
        await store.refreshStatus().value
        #expect(store.unreadableSettings == nil)
        #expect(store.cfg.layers.map(\.name) == ["Daemon"])
        #expect(!rpc.calls.contains("setConfig()"))
    }

    /// Red samples in the window's bottom left corner, where the notice puts
    /// its warning sign and nothing else is red. -1 when nothing was drawn.
    private func redMark(_ store: ConfigStore) -> Int {
        let view = SettingsRoot(store: store, tab: .general)
        guard let image = UICapture.render(view, appearance: .aqua)?.image else { return -1 }
        var red = 0
        for y in stride(from: image.pixelsHigh - 200, to: image.pixelsHigh, by: 2) {
            for x in stride(from: 0, to: 80, by: 2) {
                guard let c = image.colorAt(x: x, y: y) else { continue }
                if c.redComponent > 0.8, c.greenComponent < 0.4, c.blueComponent < 0.4 { red += 1 }
            }
        }
        return red
    }

    @Test("the window says why, below every tab")
    func windowSaysWhy() {
        let store = ConfigStore(inMemory: Config.defaultPOC)
        #expect(store.notSavedNotice == nil)
        #expect(store.editsWithoutDaemon == "changes are saved but not applied")
        #expect(redMark(store) == 0)
        store.unreadableSettings = "host.json is damaged."
        #expect(store.notSavedNotice?.hasPrefix("host.json is damaged.") == true)
        #expect(store.editsWithoutDaemon == "changes are not saved")
        #expect(redMark(store) > 20, "the window shows no notice")
    }
}
