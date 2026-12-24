import Foundation

/// A change to a text: `length` UTF-16 units from `at` on give way to `text`.
/// The changes of a list are in order, each with its place in the text as it
/// was before any of them.
public struct TextEdit: Equatable, Sendable {
    public let at: Int
    public let length: Int
    public let text: String

    public init(at: Int, length: Int = 0, text: String) {
        self.at = at
        self.length = length
        self.text = text
    }

    static func list(_ answer: JSON) -> [TextEdit] {
        answer.array.compactMap { e in
            guard let at = e["at"].int, let length = e["length"].int else { return nil }
            return TextEdit(at: at, length: length, text: e["text"].str)
        }
    }

    /// The text after the changes.
    public static func apply(_ edits: [TextEdit], to text: String) -> String {
        let out = NSMutableString(string: text)
        for e in edits.reversed() {
            out.replaceCharacters(in: NSRange(location: e.at, length: e.length), with: e.text)
        }
        return out as String
    }

    /// Where a place in the text is after the changes.
    public static func moved(_ place: Int, by edits: [TextEdit]) -> Int {
        var shift = 0
        for e in edits {
            let size = (e.text as NSString).length
            if e.at + e.length <= place {
                shift += size - e.length
            } else if e.at < place {
                return e.at + shift + min(place - e.at, size)
            } else {
                break
            }
        }
        return place + shift
    }
}

/// The text of a file while it is being edited. What is written here and
/// what other programs write to the file go together, line by line, and the
/// file keeps its encoding.
@MainActor
public final class TextFile {
    /// What to do when both changed the same lines: go by what was typed
    /// here, go by the file, or keep the text in a file of its own.
    public enum Choice: String, Sendable {
        case mine, theirs, aside
    }

    public enum Outcome: Equatable, Sendable {
        /// The file and the text say the same.
        case settled
        /// Both changed the same lines, so nothing was done.
        case clash
        /// The text is in a file of its own, at this path.
        case aside(String)
    }

    public private(set) var path: String
    public private(set) var text = ""
    /// The text that the editor and the file have in common: what differs
    /// from it here was typed since.
    private var was = ""
    /// The version of the file that says exactly that. None when the file
    /// says more, which the next write must not go over.
    private var version = ""
    private var encoding = "utf-8"
    private var gone = false
    /// A write on its way, and the text it brings.
    private var sent: (request: Request, text: String)?
    private var last: Task<Void, Never>?
    private let engine: Engine

    /// Makes the changes of another program in the editor.
    public var onEdits: ([TextEdit]) -> Void = { _ in }
    /// The file had to become UTF-8, for a character that its encoding lacks.
    public var onConverted: (String) -> Void = { _ in }
    /// Whether the editor can take no changes just now, as while a character
    /// is being composed.
    public var busy: () -> Bool = { false }

    public init(path: String, engine: Engine) {
        self.path = path
        self.engine = engine
    }

    public var unsaved: Bool { !gone && !same(text, was) }

    public func load() async throws -> String {
        let r = try await engine.text(path)
        text = r.text
        was = r.text
        version = r.version
        encoding = r.encoding
        return r.text
    }

    /// Takes note of what the editor says now.
    public func typed(_ text: String) { self.text = text }

    /// Writes what was typed.
    @discardableResult
    public func save(_ choice: Choice? = nil) async throws -> Outcome {
        try await inTurn { try await self.write(choice) }
    }

    /// Takes in what another program wrote to the file.
    @discardableResult
    public func refresh() async throws -> Outcome {
        try await inTurn { try await self.look() }
    }

    /// Lets the file be renamed between two writes, and follows it.
    public func follow(to path: String, _ rename: @escaping @MainActor () async throws -> Void) async throws {
        try await inTurn {
            try await rename()
            self.path = path
        }
    }

    /// The file was thrown away, and the text with it.
    public func discard() { gone = true }

    /// Writes what was typed before it returns, as when the application ends.
    public func saveNow() throws {
        if let (request, mine) = sent {
            sent = nil
            let reply = request.wait()
            if reply.ok { settle(try Engine.check(reply), mine) }
        }
        guard unsaved else { return }
        let mine = text
        var reply = engine.call("PUT", place, body: Data(mine.utf8))
        if reply.status == 409 {
            reply = engine.call("POST", "/api/fs/merge", headers: Self.json, body: question(mine, .aside))
        }
        settle(try Engine.check(reply), mine)
    }

    /// Keeps the text among Kurt's own files, when it could not be written
    /// where it belongs.
    public func rescue() throws -> URL {
        let folder = engine.dataDirectory.appendingPathComponent("unsaved", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let taken = try Set(FileManager.default.contentsOfDirectory(atPath: folder.path))
        let file = folder.appendingPathComponent(Paths.fresh(Paths.basename(path), taken: taken))
        try Data(text.utf8).write(to: file, options: .atomic)
        was = text
        return file
    }

    // MARK: - One after the other

    /// Does one thing at a time: a write that overtook another would take it
    /// for the work of another program.
    private func inTurn<T: Sendable>(_ work: @escaping @MainActor () async throws -> T) async throws -> T {
        let before = last
        let now = Task { @MainActor () async throws -> T in
            await before?.value
            return try await work()
        }
        last = Task { _ = try? await now.value }
        return try await now.value
    }

    /// The answer to a write of `mine`, or nothing when `saveNow` has seen to
    /// it.
    private func send(_ mine: String, _ method: String, _ uri: String, _ body: Data, headers: [String: String] = [:]) async -> Reply? {
        let request = engine.start(method, uri, headers: headers, body: body)
        sent = (request, mine)
        let reply = await request.reply
        guard sent?.request === request else { return nil }
        sent = nil
        return reply
    }

    private func write(_ choice: Choice?) async throws -> Outcome {
        guard unsaved else { return .settled }
        let mine = text
        guard let reply = await send(mine, "PUT", place, Data(mine.utf8)) else { return .settled }
        if reply.status == 409 { return try await merge(choice) }
        settle(try Engine.check(reply), mine)
        return .settled
    }

    private func look() async throws -> Outcome {
        let s = try await engine.get("/api/fs/stat", ["path": path])
        guard !gone, s["exists"].isTrue, s["version"].string != version else { return .settled }
        return try await merge(nil)
    }

    private func merge(_ choice: Choice?) async throws -> Outcome {
        while true {
            while busy() { try await Task.sleep(nanoseconds: 100_000_000) }
            let mine = text
            guard let reply = await send(mine, "POST", "/api/fs/merge", question(mine, choice), headers: Self.json) else { return .settled }
            if reply.status == 409 { return .clash }
            let answer = try Engine.check(reply)
            settle(answer, mine)
            if let path = answer["aside"].string { return .aside(path) }
            let edits = TextEdit.list(answer["edits"])
            if edits.isEmpty { return .settled }
            if same(text, mine) && !busy() {
                text = TextEdit.apply(edits, to: mine)
                was = text
                version = answer["version"].str
                onEdits(edits)
                return .settled
            }
            // More was typed meanwhile: once again, with that.
        }
    }

    /// Takes note of what came of a write. The file says `mine` now; if it
    /// says more, the editor has yet to take that in.
    private func settle(_ answer: JSON, _ mine: String) {
        was = mine
        let more = !answer["edits"].array.isEmpty || !answer["aside"].isNull
        version = more ? "" : answer["version"].str
        encoding = answer["encoding"].string ?? encoding
        if let lacked = answer["lacked"].string { onConverted(lacked) }
    }

    private static let json = ["content-type": "application/json"]

    private var place: String {
        Engine.uri("/api/fs/write", ["path": path, "base": version, "encoding": encoding])
    }

    private func question(_ mine: String, _ choice: Choice?) -> Data {
        let q: JSON = [
            "path": .string(path), "text": .string(mine), "was": .string(was),
            "encoding": .string(encoding), "clash": .from(choice?.rawValue),
        ]
        return q.data()
    }

    /// Two texts can count as equal in Swift that are written differently:
    /// `é` as one character, and as a letter with an accent.
    private func same(_ a: String, _ b: String) -> Bool { a.utf8.elementsEqual(b.utf8) }
}
