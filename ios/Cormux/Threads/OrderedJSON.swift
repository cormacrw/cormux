import Foundation

/// JSON as JavaScript's `JSON.parse` reads it, with an object's keys kept in the order they were
/// written. `JSONSerialization` loses that order, and the desktop's JSON tree shows it, so the
/// reply blocks parse agent JSON with this instead. It also tells a boolean from a number,
/// which `NSNumber` doesn't.
indirect enum OrderedJSON: Equatable {
    case object([(key: String, value: OrderedJSON)])
    case array([OrderedJSON])
    case string(String)
    case number(Double)
    case bool(Bool)
    case null

    static func == (lhs: OrderedJSON, rhs: OrderedJSON) -> Bool {
        switch (lhs, rhs) {
        case let (.object(a), .object(b)):
            return a.count == b.count && zip(a, b).allSatisfy { $0.key == $1.key && $0.value == $1.value }
        case let (.array(a), .array(b)): return a == b
        case let (.string(a), .string(b)): return a == b
        case let (.number(a), .number(b)): return a == b
        case let (.bool(a), .bool(b)): return a == b
        case (.null, .null): return true
        default: return false
        }
    }

    /// Nil for anything `JSON.parse` would throw on.
    static func parse(_ text: String) -> OrderedJSON? {
        var parser = Parser(Array(text.utf8))
        guard let value = parser.value() else { return nil }
        parser.skipWhitespace()
        return parser.atEnd ? value : nil
    }

    subscript(key: String) -> OrderedJSON? {
        guard case .object(let entries) = self else { return nil }
        // A repeated key keeps its last value, as in JavaScript.
        return entries.last(where: { $0.key == key })?.value
    }

    var arrayValue: [OrderedJSON]? {
        if case .array(let items) = self { return items }
        return nil
    }

    var stringValue: String? {
        if case .string(let text) = self { return text }
        return nil
    }

    /// `Number.isFinite(value)`: only a number, never a string or boolean.
    var finiteNumber: Double? {
        if case .number(let number) = self, number.isFinite { return number }
        return nil
    }

    var isObject: Bool {
        if case .object = self { return true }
        return false
    }

    /// What `String(value)` gives in JavaScript, for labels and names.
    var jsString: String {
        switch self {
        case .string(let text): return text
        case .number(let number): return Self.format(number)
        case .bool(let flag): return flag ? "true" : "false"
        case .null: return "null"
        case .array(let items): return items.map { $0 == .null ? "" : $0.jsString }.joined(separator: ",")
        case .object: return "[object Object]"
        }
    }

    /// What `JSON.stringify(value)` gives for a scalar, for the JSON tree's leaves.
    var jsonLiteral: String {
        switch self {
        case .string(let text): return Self.quote(text)
        case .number(let number): return Self.format(number)
        case .bool(let flag): return flag ? "true" : "false"
        case .null: return "null"
        case .array: return "[]"
        case .object: return "{}"
        }
    }

    /// A number the way JavaScript prints it: `3`, not `3.0`.
    static func format(_ number: Double) -> String {
        if number == number.rounded(), abs(number) < 1e21 {
            return String(format: "%.0f", number)
        }
        return "\(number)"
    }

    private static func quote(_ text: String) -> String {
        var out = "\""
        for scalar in text.unicodeScalars {
            switch scalar {
            case "\"": out += "\\\""
            case "\\": out += "\\\\"
            case "\n": out += "\\n"
            case "\r": out += "\\r"
            case "\t": out += "\\t"
            default:
                if scalar.value < 0x20 {
                    out += String(format: "\\u%04x", scalar.value)
                } else {
                    out.unicodeScalars.append(scalar)
                }
            }
        }
        return out + "\""
    }

    private struct Parser {
        let bytes: [UInt8]
        var at = 0
        /// Agent JSON is untrusted; this bounds the recursion.
        var depth = 0

        init(_ bytes: [UInt8]) { self.bytes = bytes }

        var atEnd: Bool { at >= bytes.count }

        mutating func skipWhitespace() {
            while at < bytes.count, [0x20, 0x09, 0x0a, 0x0d].contains(bytes[at]) { at += 1 }
        }

        mutating func value() -> OrderedJSON? {
            skipWhitespace()
            guard at < bytes.count else { return nil }
            switch bytes[at] {
            case UInt8(ascii: "{"): return object()
            case UInt8(ascii: "["): return array()
            case UInt8(ascii: "\""): return string().map(OrderedJSON.string)
            case UInt8(ascii: "t"): return literal("true", .bool(true))
            case UInt8(ascii: "f"): return literal("false", .bool(false))
            case UInt8(ascii: "n"): return literal("null", .null)
            default: return number()
            }
        }

        private mutating func literal(_ word: String, _ value: OrderedJSON) -> OrderedJSON? {
            let utf8 = Array(word.utf8)
            guard at + utf8.count <= bytes.count, Array(bytes[at ..< at + utf8.count]) == utf8 else { return nil }
            at += utf8.count
            return value
        }

        private mutating func object() -> OrderedJSON? {
            depth += 1
            defer { depth -= 1 }
            guard depth < 256 else { return nil }
            at += 1
            var entries: [(key: String, value: OrderedJSON)] = []
            skipWhitespace()
            if at < bytes.count, bytes[at] == UInt8(ascii: "}") {
                at += 1
                return .object(entries)
            }
            while true {
                skipWhitespace()
                guard at < bytes.count, bytes[at] == UInt8(ascii: "\""), let key = string() else { return nil }
                skipWhitespace()
                guard at < bytes.count, bytes[at] == UInt8(ascii: ":") else { return nil }
                at += 1
                guard let child = value() else { return nil }
                entries.append((key, child))
                skipWhitespace()
                guard at < bytes.count else { return nil }
                if bytes[at] == UInt8(ascii: ",") { at += 1; continue }
                if bytes[at] == UInt8(ascii: "}") { at += 1; return .object(entries) }
                return nil
            }
        }

        private mutating func array() -> OrderedJSON? {
            depth += 1
            defer { depth -= 1 }
            guard depth < 256 else { return nil }
            at += 1
            var items: [OrderedJSON] = []
            skipWhitespace()
            if at < bytes.count, bytes[at] == UInt8(ascii: "]") {
                at += 1
                return .array(items)
            }
            while true {
                guard let item = value() else { return nil }
                items.append(item)
                skipWhitespace()
                guard at < bytes.count else { return nil }
                if bytes[at] == UInt8(ascii: ",") { at += 1; continue }
                if bytes[at] == UInt8(ascii: "]") { at += 1; return .array(items) }
                return nil
            }
        }

        private mutating func string() -> String? {
            at += 1
            var units: [UInt16] = []
            var run: [UInt8] = []
            func flushRun() {
                if !run.isEmpty {
                    units.append(contentsOf: String(decoding: run, as: UTF8.self).utf16)
                    run.removeAll()
                }
            }
            while at < bytes.count {
                let byte = bytes[at]
                if byte == UInt8(ascii: "\"") {
                    at += 1
                    flushRun()
                    return String(decoding: units, as: UTF16.self)
                }
                if byte < 0x20 { return nil }
                if byte == UInt8(ascii: "\\") {
                    flushRun()
                    at += 1
                    guard at < bytes.count else { return nil }
                    let escape = bytes[at]
                    at += 1
                    switch escape {
                    case UInt8(ascii: "\""): units.append(0x22)
                    case UInt8(ascii: "\\"): units.append(0x5c)
                    case UInt8(ascii: "/"): units.append(0x2f)
                    case UInt8(ascii: "b"): units.append(0x08)
                    case UInt8(ascii: "f"): units.append(0x0c)
                    case UInt8(ascii: "n"): units.append(0x0a)
                    case UInt8(ascii: "r"): units.append(0x0d)
                    case UInt8(ascii: "t"): units.append(0x09)
                    case UInt8(ascii: "u"):
                        guard at + 4 <= bytes.count,
                              let code = UInt16(String(decoding: bytes[at ..< at + 4], as: UTF8.self), radix: 16)
                        else { return nil }
                        units.append(code)
                        at += 4
                    default: return nil
                    }
                    continue
                }
                run.append(byte)
                at += 1
            }
            return nil
        }

        private mutating func number() -> OrderedJSON? {
            let start = at
            func digits() -> Int {
                let from = at
                while at < bytes.count, (UInt8(ascii: "0") ... UInt8(ascii: "9")).contains(bytes[at]) { at += 1 }
                return at - from
            }
            if at < bytes.count, bytes[at] == UInt8(ascii: "-") { at += 1 }
            guard at < bytes.count else { return nil }
            if bytes[at] == UInt8(ascii: "0") {
                at += 1
            } else if digits() == 0 {
                return nil
            }
            if at < bytes.count, bytes[at] == UInt8(ascii: ".") {
                at += 1
                guard digits() > 0 else { return nil }
            }
            if at < bytes.count, bytes[at] == UInt8(ascii: "e") || bytes[at] == UInt8(ascii: "E") {
                at += 1
                if at < bytes.count, bytes[at] == UInt8(ascii: "+") || bytes[at] == UInt8(ascii: "-") { at += 1 }
                guard digits() > 0 else { return nil }
            }
            return Double(String(decoding: bytes[start ..< at], as: UTF8.self)).map(OrderedJSON.number)
        }
    }
}
