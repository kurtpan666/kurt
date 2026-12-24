import Foundation

/// What a list of papers is narrowed to, and its order.
public struct PaperFilter: Equatable, Sendable {
    /// A concept of the knowledge base.
    public struct Topic: Equatable, Sendable {
        public let id: String
        public let name: String

        public init(id: String, name: String) {
            self.id = id
            self.name = name
        }
    }

    public enum Order: String, CaseIterable, Identifiable, Sendable {
        case relevance, newest, added, hot, active, top, oldest

        public var id: String { rawValue }

        public var label: String {
            switch self {
            case .relevance: return "Best Match"
            case .newest: return "Newest"
            case .added: return "Latest Additions"
            case .hot: return "Hot"
            case .active: return "Latest Comments"
            case .top: return "Most Votes"
            case .oldest: return "Oldest"
            }
        }
    }

    public var text: String
    public var tag: String?
    public var venue: String?
    public var year: String?
    /// `broken`, `questioned`, `here`, ... as the engine names them.
    public var show: String?
    public var topic: Topic?
    public var author: String?
    /// The order chosen; see `sorting` for what holds without a choice.
    public var order: Order?

    public init(text: String = "", tag: String? = nil, venue: String? = nil, year: String? = nil, show: String? = nil, topic: Topic? = nil, author: String? = nil, order: Order? = nil) {
        self.text = text
        self.tag = tag
        self.venue = venue
        self.year = year
        self.show = show
        self.topic = topic
        self.author = author
        self.order = order
    }

    public var query: String { text.trimmingCharacters(in: .whitespacesAndNewlines) }

    /// The best match first when there is something to match, else the newest.
    public var sorting: Order { order ?? (query.isEmpty ? .newest : .relevance) }

    /// Whether anything but the text narrows the list.
    public var narrowed: Bool { [tag, venue, year, show, topic?.id, author].contains { $0 != nil } }

    /// The parameters of `GET /api/corpus/search`.
    public func parameters(limit: Int, offset: Int = 0, facets: Bool = false) -> [String: String?] {
        [
            "q": query.isEmpty ? nil : query,
            "tag": tag,
            "venue": venue,
            "year_from": year,
            "year_to": year,
            "show": show,
            "topic": topic?.id,
            "author": author,
            "sort": sorting.rawValue,
            "limit": String(limit),
            "offset": offset > 0 ? String(offset) : nil,
            "facets": facets ? "true" : nil,
        ]
    }
}

/// What is said of a paper in a line, from the engine's record of it.
public enum PaperText {
    public static func year(_ paper: JSON) -> String { String(paper["date"].str.prefix(4)) }

    /// "Ada Example, Blaise Sample et al."
    public static func authors(_ paper: JSON, upTo count: Int = 3) -> String {
        let all = paper["authors"].strings
        return all.prefix(count).joined(separator: ", ") + (all.count > count ? " et al." : "")
    }

    /// Where a paper appeared: its venue, else its number on ePrint or
    /// arXiv, else the year.
    public static func place(_ paper: JSON) -> String {
        let year = year(paper)
        if let venue = paper["venue"].string, !venue.isEmpty {
            let dated = venue.range(of: #"\d{4}"#, options: .regularExpression) != nil
            return dated || year.isEmpty ? venue : "\(venue), \(year)"
        }
        if let n = paper["eprint"].string { return "ePrint \(n)" }
        if let n = paper["arxiv"].string { return year.isEmpty ? "arXiv \(n)" : "arXiv \(n), \(year)" }
        return year
    }

    public static func byline(_ paper: JSON, authors count: Int = 2) -> String {
        [authors(paper, upTo: count), place(paper)].filter { !$0.isEmpty }.joined(separator: " · ")
    }

    /// What others recorded about the paper, in a word; nothing for most.
    /// Takes a paper, or what the engine says of a cited work.
    public static func standing(_ paper: JSON) -> Verdict? {
        switch paper["standing"].string {
        case "broken": return Verdict(cls: .bad, word: "reported broken")
        case "repaired": return Verdict(cls: .open, word: "broken, then repaired")
        case "superseded": return Verdict(cls: .none, word: "superseded")
        default: return nil
        }
    }

    /// The relations that say how the paper itself fared.
    public static func reports(_ paper: JSON) -> [JSON] {
        paper["relations"].array.filter { $0["direction"].string == "in" && ["breaks", "fixes", "supersedes"].contains($0["kind"].str) }
    }

    /// "broken by", "improves": a relation seen from the paper that has it.
    public static func relation(_ r: JSON) -> String {
        let kind = r["kind"].str
        guard r["direction"].string == "in" else { return kind }
        let passive = [
            "breaks": "broken by", "fixes": "fixed by", "improves": "improved by", "implements": "implemented by",
            "supersedes": "superseded by",
        ]
        return passive[kind] ?? kind
    }
}

/// Dates as the interface writes them.
public enum When {
    private static let months = [
        "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December",
    ]

    /// The moment an RFC 3339 stamp names.
    public static func date(_ stamp: String) -> Date? {
        let f = ISO8601DateFormatter()
        if let d = f.date(from: stamp) { return d }
        f.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        return f.date(from: stamp)
    }

    /// "3 March 2025", or the year when nothing more is known.
    public static func day(_ stamp: String) -> String {
        let parts = stamp.prefix(10).split(separator: "-").compactMap { Int($0) }
        guard parts.count == 3, (1...12).contains(parts[1]) else { return String(stamp.prefix(4)) }
        return "\(parts[2]) \(months[parts[1] - 1]) \(parts[0])"
    }

    /// "just now", "5 minutes ago", "3 days ago", then the day itself.
    public static func ago(_ stamp: String, now: Date = Date()) -> String {
        guard let then = date(stamp) else { return day(stamp) }
        let seconds = now.timeIntervalSince(then)
        func count(_ unit: Double, _ name: String) -> String {
            let n = max(1, Int(seconds / unit))
            return "\(n) \(name)\(n == 1 ? "" : "s") ago"
        }
        switch seconds {
        case ..<60: return "just now"
        case ..<3600: return count(60, "minute")
        case ..<86_400: return count(3600, "hour")
        case ..<(14 * 86_400): return count(86_400, "day")
        default: return day(stamp)
        }
    }
}

/// Citing a paper in a LaTeX source.
public enum Citing {
    /// The words of a search for a paper to cite: `cite lattice signatures`.
    public static func search(_ typed: String) -> String? {
        guard typed.lowercased().hasPrefix("cite ") else { return nil }
        return String(typed.dropFirst(5)).trimmingCharacters(in: .whitespaces)
    }

    /// A citation as it is typed: what goes where, and where the cursor is
    /// afterwards. Places count UTF-16 units, as text views do.
    public struct Insertion: Equatable, Sendable {
        public let at: Int
        /// Empty when the paper is cited there already.
        public let text: String
        public let cursor: Int

        public init(at: Int, text: String, cursor: Int) {
            self.at = at
            self.text = text
            self.cursor = cursor
        }
    }

    /// Whether a citation can go at `location`: inside the document, not
    /// before it begins or after it ends. A cursor that never left the top
    /// of a file has not chosen a place.
    public static func accepts(_ location: Int, in source: String) -> Bool {
        let s = source as NSString
        guard location > 0, location <= s.length else { return false }
        let begin = s.range(of: "\\begin{document}")
        if begin.location != NSNotFound && location < NSMaxRange(begin) { return false }
        let end = s.range(of: "\\end{document}", options: .backwards)
        return end.location == NSNotFound || location <= end.location
    }

    /// How to cite `key` with the cursor at `location`. Inside the braces
    /// of a citation, or right behind one, the key joins those that are
    /// there; elsewhere the whole command goes in, tied to the word before.
    public static func insertion(of key: String, at location: Int, in source: String) -> Insertion {
        let s = source as NSString
        let at = min(max(0, location), s.length)
        let line = s.lineRange(for: NSRange(location: at, length: 0))
        let before = s.substring(with: NSRange(location: line.location, length: at - line.location))
        let after = s.substring(with: NSRange(location: at, length: NSMaxRange(line) - at))
        let command = #"\\[A-Za-z]*cite[A-Za-z]*\*?(?:\[[^\]]*\])*\{[^{}]*"#

        func keys(_ text: Substring) -> [String] {
            text.split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
        }
        if let r = before.range(of: command + "$", options: .regularExpression), let brace = before[r].lastIndex(of: "{") {
            let typed = before[before.index(after: brace)...]
            let closed = after.firstIndex(of: "}")
            let rest = closed.map { after[..<$0] } ?? ""
            if (keys(typed) + keys(rest)).contains(key) { return Insertion(at: at, text: "", cursor: at) }
            let head = typed.trimmingCharacters(in: .whitespaces)
            var text = head.isEmpty || head.hasSuffix(",") ? key : "," + key
            if closed == nil {
                text += "}"
            } else if let next = rest.first(where: { !$0.isWhitespace }), next != "," {
                text += ","
            }
            return Insertion(at: at, text: text, cursor: at + (text as NSString).length)
        }
        if let r = before.range(of: command + #"\}$"#, options: .regularExpression), let brace = before[r].lastIndex(of: "{") {
            let there = keys(before[before.index(after: brace)...].dropLast())
            if there.contains(key) { return Insertion(at: at, text: "", cursor: at) }
            let text = (there.isEmpty ? "" : ",") + key
            return Insertion(at: at - 1, text: text, cursor: at + (text as NSString).length)
        }
        let tied = before.last.map { !$0.isWhitespace && !"~([{".contains($0) } ?? false
        let text = (tied ? "~" : "") + "\\cite{\(key)}"
        return Insertion(at: at, text: text, cursor: at + (text as NSString).length)
    }

    /// Text a document still needs for the citation to work, in front of
    /// one of its lines (counted from 1).
    public struct Line: Equatable, Sendable {
        public let file: String
        public let line: Int
        public let text: String

        public init(file: String, line: Int, text: String) {
            self.file = file
            self.line = line
            self.text = text
        }
    }

    /// The lines asked for by `POST /api/corpus/cite`.
    public static func lines(_ answer: JSON) -> [Line] {
        answer["inserts"].array.compactMap { x in
            x["line"].int.map { Line(file: x["file"].str, line: $0, text: x["text"].str) }
        }
    }

    /// The source with those lines put in, for a file that is not open.
    public static func put(_ lines: [Line], into source: String) -> String {
        var all = source.components(separatedBy: "\n")
        for l in lines.sorted(by: { $0.line > $1.line }) {
            let text = l.text.hasSuffix("\n") ? String(l.text.dropLast()) : l.text
            all.insert(contentsOf: text.components(separatedBy: "\n"), at: min(max(0, l.line - 1), all.count))
        }
        return all.joined(separator: "\n")
    }
}
