import Foundation
import XCTest
@testable import Cormux

enum Fixture {
    static func data(_ name: String, _ ext: String = "json") throws -> Data {
        let bundle = Bundle(for: DecodingTests.self)
        let url = try XCTUnwrap(
            bundle.url(forResource: name, withExtension: ext)
                ?? bundle.url(forResource: name, withExtension: ext, subdirectory: "Fixtures"),
            "missing fixture \(name).\(ext)"
        )
        return try Data(contentsOf: url)
    }

    static func decode<T: Decodable>(_ type: T.Type, _ name: String) throws -> T {
        try JSONDecoder().decode(T.self, from: data(name))
    }

    /// Decodes JSON written inline, for shapes the Mac doesn't send yet.
    static func parse<T: Decodable>(_ type: T.Type, _ json: String) throws -> T {
        try JSONDecoder().decode(T.self, from: Data(json.utf8))
    }
}
