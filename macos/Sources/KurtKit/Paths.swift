import Foundation

/// What a file becomes when it is opened.
public enum FileKind: String, Sendable {
    case tex, pdf, hop, anb, formal, text, image, other
}

public enum Paths {
    /// The proof tool for each extension of a formal source.
    public static let formal: [String: String] = [
        "v": "coq", "lean": "lean", "thy": "isabelle", "ec": "easycrypt", "pv": "proverif", "spthy": "tamarin",
        "vp": "verifpal", "smt2": "z3", "fst": "fstar", "ocv": "cryptoverif", "cv": "cryptoverif", "sp": "squirrel",
    ]

    static let textExtensions: Set<String> = [
        "bib", "sty", "cls", "kl", "md", "txt", "toml", "json", "yaml", "yml", "bst", "tikz", "py", "rs", "sh", "csv",
        "gitignore", "cfg", "ini", "c", "h", "js", "ts", "bbx", "cbx", "dtx", "ins", "ltx", "log",
    ]

    public static func ext(_ path: String) -> String {
        let name = basename(path)
        guard let dot = name.lastIndex(of: "."), dot != name.startIndex else { return "" }
        return String(name[name.index(after: dot)...]).lowercased()
    }

    public static func basename(_ path: String) -> String {
        path.split(separator: "/").last.map(String.init) ?? path
    }

    /// The folder of a workspace path, without a trailing slash; empty at the top.
    public static func dirname(_ path: String) -> String {
        guard let slash = path.lastIndex(of: "/") else { return "" }
        return String(path[..<slash])
    }

    public static func join(_ dir: String, _ name: String) -> String {
        dir.isEmpty ? name : "\(dir)/\(name)"
    }

    /// The path that `link`, written in a file of the folder `dir`, leads to:
    /// `../papers/x.pdf`. Nil when it leads out of the workspace.
    public static func resolve(_ link: String, from dir: String) -> String? {
        guard !link.hasPrefix("/"), !link.hasPrefix("~") else { return nil }
        var parts = dir.split(separator: "/").map(String.init)
        for part in link.split(separator: "/") where part != "." {
            if part != ".." {
                parts.append(String(part))
            } else if parts.popLast() == nil {
                return nil
            }
        }
        return parts.isEmpty ? nil : parts.joined(separator: "/")
    }

    /// What `path` is called after `from`, which is this file or a folder it
    /// is in, was renamed to `to`; nil when that does not concern it.
    public static func moved(_ path: String, from: String, to: String) -> String? {
        if path == from { return to }
        return path.hasPrefix(from + "/") ? to + path.dropFirst(from.count) : nil
    }

    public static func kind(_ path: String) -> FileKind {
        let e = ext(path)
        switch e {
        case "tex": return .tex
        case "pdf": return .pdf
        case "hop": return .hop
        case "anb": return .anb
        default: break
        }
        if formal[e] != nil { return .formal }
        if ["png", "jpg", "jpeg", "gif", "svg", "webp", "tiff", "heic"].contains(e) { return .image }
        if e.isEmpty || textExtensions.contains(e) { return .text }
        return .other
    }

    /// A name not yet taken: `paper.tex`, `paper 2.tex`, `paper 3.tex`, ...
    public static func fresh(_ name: String, taken: Set<String>) -> String {
        guard taken.contains(name) else { return name }
        let e = ext(name)
        let stem = e.isEmpty ? name : String(name.dropLast(e.count + 1))
        var n = 2
        while true {
            let candidate = e.isEmpty ? "\(stem) \(n)" : "\(stem) \(n).\(e)"
            if !taken.contains(candidate) { return candidate }
            n += 1
        }
    }

    /// Whether the text names a paper to fetch: an address, an ePrint
    /// number or an arXiv identifier.
    public static func isPaperReference(_ q: String) -> Bool {
        let patterns = [
            #"^https?://\S+$"#,
            #"^e?print[ :]?\d{4}/\d+$"#,
            #"^arxiv[ :]?\d{4}\.\d{4,5}(v\d+)?$"#,
            #"^\d{4}\.\d{4,5}(v\d+)?$"#,
            #"^\d{4}/\d{3,5}$"#,
        ]
        return patterns.contains { q.range(of: $0, options: [.regularExpression, .caseInsensitive]) != nil }
    }

    /// Whether the text reads as a question rather than a file to find.
    public static func looksLikeQuestion(_ q: String) -> Bool {
        q.range(of: #"\?$|^(does|do|is|are|can|what|which|how|why|if|assuming|suppose)\b|[a-z_]+\(.*\)"#, options: [.regularExpression, .caseInsensitive]) != nil
    }

    /// A name typed to create a file: `new notes.hop`, or a bare name with
    /// a known extension.
    public static func newFileName(_ q: String, existing: Set<String>) -> String? {
        if let r = q.range(of: #"^new\s+(\S+\.\w+)$"#, options: [.regularExpression, .caseInsensitive]) {
            return q[r].split(separator: " ", maxSplits: 1).last.map { String($0).trimmingCharacters(in: .whitespaces) }
        }
        if q.range(of: #"^[\w./-]+\.(tex|hop|anb|bib|v|lean|thy|ec|pv|spthy|vp|smt2|fst|md|txt)$"#, options: .regularExpression) != nil, !existing.contains(q) {
            return q
        }
        return nil
    }
}

/// Fuzzy matching for the file finder: a substring scores by how early it
/// starts and how short the text is; otherwise the letters must appear in
/// order, and consecutive ones score more.
public func fuzzyScore(_ query: String, _ text: String) -> Double {
    let q = query.lowercased()
    let s = text.lowercased()
    if q.isEmpty { return 0 }
    if let r = s.range(of: q) {
        let at = Double(s.distance(from: s.startIndex, to: r.lowerBound))
        let name = Paths.basename(s)
        return 100 - at * 0.5 - Double(s.count) * 0.05 + (name.hasPrefix(q) ? 40 : 0)
    }
    let chars = Array(s)
    var i = 0
    var score = 0.0
    var last = -1
    for c in q {
        var j = i
        while j < chars.count && chars[j] != c { j += 1 }
        if j >= chars.count { return -1 }
        score += j == last + 1 ? 3 : 1
        last = j
        i = j + 1
    }
    return score - Double(chars.count) * 0.05
}
