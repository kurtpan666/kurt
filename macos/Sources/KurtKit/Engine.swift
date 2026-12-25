import CKurt
import Foundation

/// An error the engine answered with, or one on the way to it.
public struct EngineError: LocalizedError, Sendable {
    public let status: Int
    public let message: String
    /// The whole answer: some errors carry more, such as the `line` of a
    /// source error.
    public let body: JSON

    public init(status: Int, message: String, body: JSON = .null) {
        self.status = status
        self.message = message
        self.body = body
    }

    public var errorDescription: String? { message }
}

/// The engine's answer to one request.
public struct Reply: Sendable {
    public let status: Int
    public let headers: [String: String]
    public let body: Data

    public var ok: Bool { (200..<300).contains(status) }
    public var text: String { String(decoding: body, as: UTF8.self) }
    public func json() throws -> JSON { try JSON(data: body) }
}

/// A request on its way. Its answer can be awaited, and it can be waited for
/// where nothing can be awaited any more, as when the application ends.
final class Request: @unchecked Sendable {
    private let group = DispatchGroup()
    private var answer = Reply(status: 500, headers: [:], body: Data())

    init(on queue: DispatchQueue, _ work: @escaping @Sendable () -> Reply) {
        group.enter()
        queue.async {
            self.answer = work()
            self.group.leave()
        }
    }

    func wait() -> Reply {
        group.wait()
        return answer
    }

    var reply: Reply {
        get async {
            await withCheckedContinuation { cont in
                group.notify(queue: .global(qos: .userInitiated)) { cont.resume(returning: self.answer) }
            }
        }
    }
}

/// Kurt's engine for one workspace folder, linked into the application.
///
/// Requests go to the engine's API (`GET /api/status`, `POST /api/ask`, ...)
/// without any socket. They run on a queue of their own, so awaiting one
/// never blocks the main thread or Swift's cooperative pool.
public final class Engine: @unchecked Sendable {
    private let handle: OpaquePointer
    private static let queue = DispatchQueue(label: "kurt.engine", qos: .userInitiated, attributes: .concurrent)

    public let workspace: URL
    public let dataDirectory: URL

    public static var version: String { String(cString: kurt_version()) }

    /// Where Kurt keeps what it derives; shared with the `kurt` command.
    public static var defaultDataDirectory: URL {
        if let custom = ProcessInfo.processInfo.environment["KURT_DATA"], !custom.isEmpty {
            return URL(fileURLWithPath: custom, isDirectory: true)
        }
        let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? URL(fileURLWithPath: NSHomeDirectory()).appendingPathComponent("Library/Application Support")
        return support.appendingPathComponent("kurt", isDirectory: true)
    }

    /// Opens a workspace. Loading the knowledge base takes a moment the
    /// first time in a process; call this off the main thread.
    public init(workspace: URL, dataDirectory: URL = Engine.defaultDataDirectory, corpusURL: String? = nil) throws {
        var config: [String: Any] = [
            "data_dir": dataDirectory.path,
            "workspace": workspace.path,
        ]
        if let corpusURL, !corpusURL.isEmpty { config["corpus_url"] = corpusURL }
        let json = String(decoding: try JSONSerialization.data(withJSONObject: config), as: UTF8.self)
        var error: UnsafeMutablePointer<CChar>?
        guard let h = kurt_engine_open(json, &error) else {
            let message = error.map { String(cString: $0) } ?? "the engine could not open \(workspace.path)"
            if let error { kurt_string_free(error) }
            throw EngineError(status: 500, message: message)
        }
        handle = h
        self.workspace = workspace
        self.dataDirectory = dataDirectory
    }

    /// Opens a workspace without blocking the caller.
    public static func open(workspace: URL, dataDirectory: URL = Engine.defaultDataDirectory, corpusURL: String? = nil) async throws -> Engine {
        try await withCheckedThrowingContinuation { cont in
            queue.async {
                cont.resume(with: Result { try Engine(workspace: workspace, dataDirectory: dataDirectory, corpusURL: corpusURL) })
            }
        }
    }

    deinit {
        kurt_engine_close(handle)
    }

    /// Answers a request synchronously. Prefer `send`.
    public func call(_ method: String, _ uri: String, headers: [String: String] = [:], body: Data? = nil) -> Reply {
        let headerJSON = headers.isEmpty ? nil : String(decoding: (try? JSONSerialization.data(withJSONObject: headers)) ?? Data("{}".utf8), as: UTF8.self)
        let response: KurtResponse = {
            if let body, !body.isEmpty {
                return body.withUnsafeBytes { raw in
                    kurt_engine_request(handle, method, uri, headerJSON, raw.bindMemory(to: UInt8.self).baseAddress, raw.count)
                }
            }
            return kurt_engine_request(handle, method, uri, headerJSON, nil, 0)
        }()
        defer { kurt_response_free(response) }
        let data = response.body_len > 0 ? (response.body.map { Data(bytes: $0, count: response.body_len) } ?? Data()) : Data()
        var parsed: [String: String] = [:]
        if let h = response.headers, let obj = try? JSONSerialization.jsonObject(with: Data(String(cString: h).utf8)) as? [String: String] {
            parsed = obj
        }
        return Reply(status: Int(response.status), headers: parsed, body: data)
    }

    public func send(_ method: String, _ uri: String, headers: [String: String] = [:], body: Data? = nil) async -> Reply {
        await withCheckedContinuation { cont in
            Engine.queue.async { cont.resume(returning: self.call(method, uri, headers: headers, body: body)) }
        }
    }

    /// Sends a request whose answer can be waited for as well.
    func start(_ method: String, _ uri: String, headers: [String: String] = [:], body: Data? = nil) -> Request {
        Request(on: Engine.queue) { self.call(method, uri, headers: headers, body: body) }
    }

    /// Sends a request and reads a JSON answer; an error status throws.
    public func json(_ method: String, _ path: String, query: [String: String?] = [:], body: JSON? = nil) async throws -> JSON {
        let reply = await send(method, Engine.uri(path, query), headers: body == nil ? [:] : ["content-type": "application/json"], body: body?.data())
        return try Engine.check(reply)
    }

    public func get(_ path: String, _ query: [String: String?] = [:]) async throws -> JSON {
        try await json("GET", path, query: query)
    }

    public func post(_ path: String, _ body: JSON = [:], query: [String: String?] = [:]) async throws -> JSON {
        try await json("POST", path, query: query, body: body)
    }

    /// Hands over a file as it is, such as a PDF.
    public func post(_ path: String, data: Data, query: [String: String?] = [:]) async throws -> JSON {
        let reply = await send("POST", Engine.uri(path, query), headers: ["content-type": "application/octet-stream"], body: data)
        return try Engine.check(reply)
    }

    /// Reads a file of the workspace with its version.
    public func read(_ path: String) async throws -> (data: Data, version: String) {
        let reply = await send("GET", Engine.uri("/api/fs/read", ["path": path]))
        if !reply.ok { _ = try Engine.check(reply) }
        return (reply.body, reply.headers["x-kurt-version"] ?? "")
    }

    /// Reads a file as a text, and says how it is encoded.
    public func text(_ path: String) async throws -> (text: String, version: String, encoding: String) {
        let reply = await send("GET", Engine.uri("/api/fs/read", ["path": path, "text": "true"]))
        if !reply.ok { _ = try Engine.check(reply) }
        return (reply.text, reply.headers["x-kurt-version"] ?? "", reply.headers["x-kurt-encoding"] ?? "utf-8")
    }

    /// Writes a file; with `base`, refuses (status 409) when the file
    /// changed on disk since that version. Returns the new version.
    /// The bytes are a text in UTF-8 when an `encoding` for the file is given.
    @discardableResult
    public func write(_ path: String, _ data: Data, base: String?, encoding: String? = nil) async throws -> String {
        let reply = await send("PUT", Engine.uri("/api/fs/write", ["path": path, "base": base, "encoding": encoding]), body: data)
        return try Engine.check(reply)["version"].str
    }

    public static func uri(_ path: String, _ query: [String: String?]) -> String {
        let items = query.compactMap { k, v in v.map { URLQueryItem(name: k, value: $0) } }.sorted { $0.name < $1.name }
        guard !items.isEmpty else { return path }
        var c = URLComponents()
        c.queryItems = items
        // `+` would be read as a space.
        let q = (c.percentEncodedQuery ?? "").replacingOccurrences(of: "+", with: "%2B")
        return "\(path)?\(q)"
    }

    static func check(_ reply: Reply) throws -> JSON {
        let body = (try? reply.json()) ?? .null
        guard reply.ok else {
            let message = body["error"].string ?? (reply.text.isEmpty ? "error \(reply.status)" : reply.text)
            throw EngineError(status: reply.status, message: message, body: body)
        }
        return body
    }
}
