// SettingsFile.swift — `host.json` as the app reads and writes it when the
// daemon is down.
//
// A file that could not be read used to come back as `nil`, exactly like a
// file that is not there. The store showed its defaults for both, and the
// next edit wrote them over settings that only needed a comma or a
// permission put right. The two are different answers here, and the write
// refuses to replace a file it cannot read.

import Foundation

/// What the settings file holds.
enum SettingsOnDisk: Equatable, Sendable {
    /// No file yet: defaults are the truth, and an edit creates it.
    case missing
    case read(Config)
    /// A file is there and its settings are not known. The text says why.
    case unreadable(String)
}

/// A save refused because it would replace settings nobody could read.
struct UnreadableSettings: LocalizedError, Equatable {
    let why: String
    var errorDescription: String? { why }
}

struct SettingsFile: Sendable {
    let url: URL

    func load() -> SettingsOnDisk {
        let data: Data
        do {
            data = try Data(contentsOf: url)
        } catch CocoaError.fileReadNoSuchFile where !isLink {
            return .missing
        } catch {
            return .unreadable(error.localizedDescription)
        }
        let config: Config
        do {
            config = try JSONDecoder().decode(Config.self, from: data)
        } catch {
            let what = (error as? DecodingError)?.summary ?? error.localizedDescription
            return .unreadable("\(url.lastPathComponent) is not readable settings: \(what).")
        }
        // The app never saves none, and the daemon refuses such a file too
        // (`HostConfig::parse`).
        guard !config.layers.isEmpty else {
            return .unreadable("\(url.lastPathComponent) has no layers.")
        }
        return .read(config)
    }

    /// Asks the file again before replacing it: it may have been damaged
    /// since the settings on screen were loaded.
    func save(_ config: Config) throws {
        if case .unreadable(let why) = load() { throw UnreadableSettings(why: why) }
        try FileManager.default.createDirectory(
            at: url.deletingLastPathComponent(), withIntermediateDirectories: true
        )
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
        try encoder.encode(config).write(to: url, options: .atomic)
    }

    /// A link whose target is away (a volume not mounted) reads as "no such
    /// file", and an atomic write would replace the link.
    private var isLink: Bool {
        (try? FileManager.default.destinationOfSymbolicLink(atPath: url.path)) != nil
    }
}
