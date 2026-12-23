// StrictDecoding.swift — a value that is there is read or refused.
//
// The settings types used `try?` with a default for every field, so an
// action this app did not know became "none" on screen and the next edit
// saved that over it. The daemon refuses such a file, and so does this: a
// key may be absent, but one that is there has to make sense.

import Foundation

extension KeyedDecodingContainer {
    /// The value under the first of `keys` that is there; nil when none is.
    /// The keys are spellings of one field. A null is refused, as the daemon
    /// refuses it wherever its own field cannot be unset.
    func value<T: Decodable>(_ type: T.Type, _ keys: Key...) throws -> T? {
        guard let key = keys.first(where: contains) else { return nil }
        return try decode(type, forKey: key)
    }

    /// The same for a field that may be unset, where null means unset.
    func optional<T: Decodable>(_ type: T.Type, _ keys: Key...) throws -> T? {
        guard let key = keys.first(where: contains) else { return nil }
        return try decodeIfPresent(type, forKey: key)
    }
}

/// In an extension, so the memberwise initialiser stays.
extension KeyChordSpec {
    init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        key = try c.decode(UInt16.self, forKey: .key)
        mods = try c.decode([String].self, forKey: .mods)
        label = try c.value(String.self, .label)
    }
}

extension DecodingError {
    /// What is wrong and where, on one line: `layers.0.press.type: ...`.
    var summary: String {
        let context: Context
        let path: [any CodingKey]
        switch self {
        case .keyNotFound(let key, let found):
            context = found
            path = found.codingPath + [key]
        case .typeMismatch(_, let found), .valueNotFound(_, let found), .dataCorrupted(let found):
            context = found
            path = found.codingPath
        @unknown default:
            return localizedDescription
        }
        let place = path.map { $0.intValue.map(String.init) ?? $0.stringValue }.joined(separator: ".")
        let what = context.debugDescription.trimmingCharacters(in: CharacterSet(charactersIn: ". "))
        return place.isEmpty ? what : "\(place): \(what)"
    }
}
