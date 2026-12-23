// The app and the daemon read the same files (AK.DEFAULTSOVERWRITE).
//
// The app decoded what it did not know as "none" and the next edit saved
// that; the daemon refused the same file. One list of settings, read here
// and by tests/settings_agreement.rs, holds both to one answer.

import Foundation
import Testing

@testable import AntiknobUI

@Suite("The app reads the settings the daemon reads, and no others")
struct SettingsAgreementTests {
    @Test("every listed file is read or refused as listed")
    func agreement() throws {
        let list = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().appendingPathComponent("tests/fixtures/settings_agreement.json")
        let rows = try #require(
            JSONSerialization.jsonObject(with: Data(contentsOf: list)) as? [[String: Any]]
        )
        #expect(rows.count > 30)
        let file = FileManager.default.temporaryDirectory
            .appendingPathComponent("antiknob-\(UUID().uuidString).json")
        defer { try? FileManager.default.removeItem(at: file) }
        for row in rows {
            let name = try #require(row["name"] as? String)
            let settings = try #require(row["settings"])
            try JSONSerialization.data(withJSONObject: settings).write(to: file)
            let answer = SettingsFile(url: file).load()
            if case .read = answer {
                #expect(row["readable"] as? Bool == true, "\(name): read")
            } else {
                #expect(row["readable"] as? Bool == false, "\(name): \(answer)")
            }
        }
    }

    @Test("the reason names what is wrong and where")
    func reason() throws {
        let file = FileManager.default.temporaryDirectory
            .appendingPathComponent("antiknob-\(UUID().uuidString).json")
        defer { try? FileManager.default.removeItem(at: file) }
        let text = #"{"layers": [{"name": "Mine", "press": {"type": "teleport"}}]}"#
        try Data(text.utf8).write(to: file)
        guard case .unreadable(let why) = SettingsFile(url: file).load() else {
            Issue.record("an unknown action was read")
            return
        }
        #expect(why.contains("teleport"))
        #expect(why.contains("layers.0.press.type"))
    }

    /// The daemon folds the retired key into the list on load; dropping it
    /// here would save "nothing is bound" over a bound knob.
    @Test("the retired bound layer is kept")
    func retiredBinding() throws {
        let text = #"{"layers": [{"name": "Mine"}], "boundDeviceLayer": 2}"#
        let config = try JSONDecoder().decode(Config.self, from: Data(text.utf8))
        #expect(config.boundDeviceLayers == [2])
    }
}
