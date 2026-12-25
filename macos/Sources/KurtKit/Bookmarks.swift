import Foundation

/// Where someone was in a document, to come back to.
public struct Bookmark: Codable, Equatable, Sendable {
    /// The cursor in a text, in characters from its start.
    public var cursor: Int?
    /// What was read: a page of a PDF, or the passage of a typeset page that
    /// starts on this line of its source. None at the top.
    public var at: Int?
    /// How far down that page or passage, in parts of its height.
    public var part: Double?
    /// The paper that was shown beside it.
    public var beside: String?

    public init(cursor: Int? = nil, at: Int? = nil, part: Double? = nil, beside: String? = nil) {
        self.cursor = cursor
        self.at = at
        self.part = part
        self.beside = beside
    }
}

/// The bookmarks of the documents that were left last, by their full paths.
public struct Bookmarks: Codable, Equatable, Sendable {
    private struct Entry: Codable, Equatable, Sendable {
        var path: String
        var mark: Bookmark
    }

    static let most = 300
    /// The one left last comes first.
    private var entries: [Entry] = []

    public init() {}

    public subscript(path: String) -> Bookmark? {
        get { entries.first { $0.path == path }?.mark }
        set {
            entries.removeAll { $0.path == path }
            if let newValue { entries.insert(Entry(path: path, mark: newValue), at: 0) }
            entries = Array(entries.prefix(Bookmarks.most))
        }
    }

    /// A file, or a folder with files in it, was renamed.
    public mutating func move(from: String, to: String) {
        for i in entries.indices { entries[i].path = Paths.moved(entries[i].path, from: from, to: to) ?? entries[i].path }
    }
}
