import Foundation

/// A JSON value as the engine sends it. The engine's answers are large and
/// varied; views read what they need with subscripts, the way the answers
/// are documented, instead of mirroring every shape in a type.
public enum JSON: Equatable, Sendable {
    case null
    case bool(Bool)
    case number(Double)
    case string(String)
    case array([JSON])
    case object([String: JSON])

    public init(data: Data) throws {
        let any = try JSONSerialization.jsonObject(with: data, options: [.fragmentsAllowed])
        self = JSON(any: any)
    }

    public init(any: Any?) {
        switch any {
        case nil, is NSNull: self = .null
        case let n as NSNumber:
            // NSNumber hides booleans; tell them apart by their type.
            if CFGetTypeID(n) == CFBooleanGetTypeID() { self = .bool(n.boolValue) } else { self = .number(n.doubleValue) }
        case let s as String: self = .string(s)
        case let a as [Any]: self = .array(a.map { JSON(any: $0) })
        case let d as [String: Any]: self = .object(d.mapValues { JSON(any: $0) })
        default: self = .null
        }
    }

    public subscript(key: String) -> JSON {
        if case .object(let d) = self { return d[key] ?? .null }
        return .null
    }

    public subscript(index: Int) -> JSON {
        if case .array(let a) = self, a.indices.contains(index) { return a[index] }
        return .null
    }

    public var isNull: Bool { self == .null }

    public var string: String? {
        switch self {
        case .string(let s): return s
        case .number(let n): return n == n.rounded() && abs(n) < 1e15 ? String(Int(n)) : String(n)
        case .bool(let b): return b ? "true" : "false"
        default: return nil
        }
    }

    /// The string, or empty.
    public var str: String { string ?? "" }

    public var double: Double? {
        switch self {
        case .number(let n): return n
        case .string(let s): return Double(s)
        default: return nil
        }
    }

    /// None for a number that is too large, as for no number at all.
    public var int: Int? { double.flatMap { Int(exactly: $0.rounded(.towardZero)) } }

    public var bool: Bool? {
        if case .bool(let b) = self { return b }
        return nil
    }

    /// True only for `true`.
    public var isTrue: Bool { bool == true }

    public var array: [JSON] {
        if case .array(let a) = self { return a }
        return []
    }

    public var object: [String: JSON] {
        if case .object(let d) = self { return d }
        return [:]
    }

    /// The keys of an object, in a stable order.
    public var keys: [String] { object.keys.sorted() }

    /// The object with another value under `key`.
    public func with(_ key: String, _ value: JSON) -> JSON {
        var d = object
        d[key] = value
        return .object(d)
    }

    public var strings: [String] { array.compactMap(\.string) }

    /// Plain Foundation values, for `JSONSerialization`.
    public var any: Any {
        switch self {
        case .null: return NSNull()
        case .bool(let b): return b
        case .number(let n): return n
        case .string(let s): return s
        case .array(let a): return a.map(\.any)
        case .object(let d): return d.mapValues(\.any)
        }
    }

    public func data(pretty: Bool = false) -> Data {
        let options: JSONSerialization.WritingOptions = pretty ? [.prettyPrinted, .sortedKeys, .fragmentsAllowed, .withoutEscapingSlashes] : [.fragmentsAllowed, .withoutEscapingSlashes]
        return (try? JSONSerialization.data(withJSONObject: any, options: options)) ?? Data("null".utf8)
    }

    public func text(pretty: Bool = false) -> String {
        String(decoding: data(pretty: pretty), as: UTF8.self)
    }
}

extension JSON: ExpressibleByStringLiteral, ExpressibleByIntegerLiteral, ExpressibleByFloatLiteral, ExpressibleByBooleanLiteral, ExpressibleByArrayLiteral, ExpressibleByDictionaryLiteral, ExpressibleByNilLiteral {
    public init(stringLiteral value: String) { self = .string(value) }
    public init(integerLiteral value: Int) { self = .number(Double(value)) }
    public init(floatLiteral value: Double) { self = .number(value) }
    public init(booleanLiteral value: Bool) { self = .bool(value) }
    public init(arrayLiteral elements: JSON...) { self = .array(elements) }
    public init(dictionaryLiteral elements: (String, JSON)...) {
        self = .object(Dictionary(elements, uniquingKeysWith: { _, b in b }))
    }
    public init(nilLiteral: ()) { self = .null }
}

public extension JSON {
    static func from(_ s: String?) -> JSON { s.map { .string($0) } ?? .null }
    static func from(_ a: [String]) -> JSON { .array(a.map { .string($0) }) }
    static func from(_ n: Int?) -> JSON { n.map { .number(Double($0)) } ?? .null }
}
