import Foundation

/// An array that keeps the elements it can read and drops the rest, so one row in a shape this
/// build doesn't know never costs the whole list.
struct LossyArray<Element: Decodable>: Decodable {
    var elements: [Element]

    private struct Skipped: Decodable {}

    init(_ elements: [Element] = []) {
        self.elements = elements
    }

    init(from decoder: Decoder) throws {
        var container = try decoder.unkeyedContainer()
        var elements: [Element] = []
        if let count = container.count { elements.reserveCapacity(count) }
        while !container.isAtEnd {
            if let element = try? container.decode(Element.self) {
                elements.append(element)
            } else {
                // Step past the element that didn't read.
                _ = try? container.decode(Skipped.self)
            }
        }
        self.elements = elements
    }
}

extension KeyedDecodingContainer {
    /// A list that is absent, null or partly unreadable reads as what could be read of it.
    func lossy<T: Decodable>(_ type: T.Type, _ key: Key) -> [T] {
        ((try? decodeIfPresent(LossyArray<T>.self, forKey: key)) ?? nil)?.elements ?? []
    }

    /// A value that is absent, null or of another type reads as `fallback`.
    func value<T: Decodable>(_ key: Key, or fallback: T) -> T {
        ((try? decodeIfPresent(T.self, forKey: key)) ?? nil) ?? fallback
    }

    func optional<T: Decodable>(_ type: T.Type, _ key: Key) -> T? {
        (try? decodeIfPresent(T.self, forKey: key)) ?? nil
    }
}

/// A wire enum that keeps a word this build doesn't know rather than failing on it.
protocol LenientEnum: RawRepresentable, Decodable, Equatable where RawValue == String {
    static var unknown: Self { get }
}

extension LenientEnum {
    init(from decoder: Decoder) throws {
        let word = try decoder.singleValueContainer().decode(String.self)
        self = Self(rawValue: word) ?? Self.unknown
    }
}

struct AnyKey: CodingKey {
    var stringValue: String
    var intValue: Int? { nil }
    init(_ string: String) { stringValue = string }
    init?(stringValue: String) { self.stringValue = stringValue }
    init?(intValue: Int) { nil }
}
