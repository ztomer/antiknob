// An edit the daemon refused, or that could not be written, says so.
//
// The store showed "Saved" as it sent the edit off, took a refusal from the
// daemon as "not reachable" and wrote the file itself, and dropped every
// other failure.

import Foundation
import Testing

@testable import AntiknobUI

@Suite("An edit that was not saved says so")
@MainActor
struct FailedSaveTests {
    private func connected() -> (FakeDaemonRPC, ConfigStore) {
        let rpc = FakeDaemonRPC()
        rpc.config = Config(layers: [LayerConfig(name: "Mine")])
        return (rpc, ConfigStore(persistingThrough: rpc))
    }

    private func edit(_ store: ConfigStore, lines: Int32 = 9) async {
        store.cfg.scrollLinesPerDetent = lines
        await store.lastWrite?.value
    }

    @Test("a refusal by the daemon is shown, and the app does not write the file itself")
    func refused() async {
        let (rpc, store) = connected()
        rpc.failure = SocketError.serverError("host.json is damaged.")
        await edit(store)
        #expect(!rpc.calls.contains("saveConfigToDisk()"))
        #expect(store.notSavedNotice?.contains("host.json is damaged.") == true)
        #expect(store.lastSaved == nil, "the window said Saved")

        rpc.failure = nil
        await edit(store, lines: 5)
        #expect(store.notSavedNotice == nil)
        #expect(store.lastSaved != nil)
    }

    @Test("a daemon that cannot be reached leaves the edit to the file, and a failed write is shown", arguments: [
        SocketError.cannotConnect("/s") as any Error, CocoaError(.fileWriteOutOfSpace)
    ])
    func notReached(failure: any Error) async {
        let (rpc, store) = connected()
        rpc.failure = failure
        await edit(store)
        #expect(rpc.calls.suffix(2) == ["setConfig()", "saveConfigToDisk()"])
        #expect(store.notSavedNotice?.contains("not saved") == true)
        #expect(store.editsWithoutDaemon == "changes are not saved")
        #expect(store.unreadableSettings == nil, "the next edit must be tried")
        #expect(store.lastSaved == nil, "the window said Saved")
        rpc.failure = nil
        store.adoptSettingsIfChanged()
        #expect(store.notSavedNotice == nil, "the window shows the daemon's settings again")
    }

    @Test("the daemon's status says it could not read the file, until it can")
    func statusSaysWhy() async {
        let (rpc, store) = connected()
        rpc.status = ["settings_error": "host.json is damaged."]
        await store.refreshStatus().value
        #expect(store.notSavedNotice?.hasPrefix("host.json is damaged.") == true)
        await edit(store)
        #expect(!rpc.calls.contains("setConfig()"))

        rpc.status = [:]
        rpc.config = Config(layers: [LayerConfig(name: "Repaired")])
        await store.refreshStatus().value
        #expect(store.notSavedNotice == nil)
        #expect(store.cfg.layers.map(\.name) == ["Repaired"])
    }

    /// Each write is the whole config, so an older one landing last would
    /// undo the newer edit.
    @Test("the latest edit is the one that ends up saved")
    func latestWins() async {
        let (rpc, store) = connected()
        for lines in 4...12 { store.cfg.scrollLinesPerDetent = Int32(lines) }
        await store.lastWrite?.value
        #expect(rpc.saved?.scrollLinesPerDetent == 12)
    }
}
