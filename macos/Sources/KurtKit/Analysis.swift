import Foundation

/// Sub- and superscripts in the plain text of statements, as Kurt writes
/// them when it reads a PDF or a LaTeX source: `Adv^{prg}_G(D_1)`,
/// `2^{-n}`, `Adv^prg_G`. A scripted part is a braced group, or a run of
/// letters and digits (with a leading sign) after `^` or `_`.
public indirect enum ScriptPart: Equatable, Sendable {
    case text(String)
    case script(sup: Bool, body: [ScriptPart])
    /// An address in prose, under the words that stand for it.
    case link(String, URL)
}

/// The parts of a statement; with `prose`, of a title, an abstract or a
/// comment, where `some_name` between longer words is a name and not a
/// subscript, and addresses are links; with `names`, of what Kurt says about
/// concepts, where `_` is never a subscript, but the ₂ of Σ₂ᵖ is one.
public func scriptParts(_ s: String, prose: Bool = false, names: Bool = false) -> [ScriptPart] {
    guard prose, s.contains("://") else { return scripts(spelledOut(s), prose: prose, names: names) }
    var out: [ScriptPart] = []
    var rest = s[...]
    for link in Hyperlink.all(in: s) {
        out += scripts(spelledOut(String(rest[..<link.range.lowerBound])), prose: true, names: names)
        out.append(.link(link.words, link.url))
        rest = s[link.range.upperBound...]
    }
    return out + scripts(spelledOut(String(rest)), prose: true, names: names)
}

/// A link in prose: `[words](address)`, or an address as it stands.
private struct Hyperlink {
    let range: Range<String.Index>
    let words: String
    let url: URL

    private static let pattern = try? NSRegularExpression(pattern: #"\[([^\]\n]+)\]\((https?://[^\s)]+)\)|https?://[^\s<>"]+"#)

    static func all(in s: String) -> [Hyperlink] {
        guard let pattern else { return [] }
        var out: [Hyperlink] = []
        for m in pattern.matches(in: s, range: NSRange(s.startIndex..., in: s)) {
            guard let whole = Range(m.range, in: s) else { continue }
            if let words = Range(m.range(at: 1), in: s), let to = Range(m.range(at: 2), in: s) {
                if let url = URL(string: String(s[to])) { out.append(Hyperlink(range: whole, words: String(s[words]), url: url)) }
                continue
            }
            // What ends the sentence does not belong to the address.
            var end = whole.upperBound
            while end > whole.lowerBound, let last = s[whole.lowerBound..<end].last, ".,;:!?'\u{2019}\u{201D})]".contains(last) {
                let address = s[whole.lowerBound..<end]
                if last == ")" && address.filter({ $0 == "(" }).count >= address.filter({ $0 == ")" }).count { break }
                end = s.index(before: end)
            }
            let range = whole.lowerBound..<end
            if let url = URL(string: String(s[range])) { out.append(Hyperlink(range: range, words: String(s[range]), url: url)) }
        }
        return out
    }
}

/// Raised and lowered characters as Unicode has them, and what they are
/// when a font sets them itself; few fonts have all of them.
private let raised = Dictionary(uniqueKeysWithValues: zip("⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻⁼⁽⁾ᵃᵇᶜᵈᵉᶠᵍʰⁱʲᵏˡᵐⁿᵒᵖʳˢᵗᵘᵛʷˣʸᶻ", "0123456789+-=()abcdefghijklmnoprstuvwxyz"))
private let lowered = Dictionary(uniqueKeysWithValues: zip("₀₁₂₃₄₅₆₇₈₉₊₋₌₍₎ₐₑₕᵢⱼₖₗₘₙₒₚᵣₛₜᵤᵥₓ", "0123456789+-=()aehijklmnoprstuvx"))

/// The signs of scripts that were raised or lowered characters.
private let up: Character = "\u{E001}", down: Character = "\u{E002}"

/// Σ₂ᵖ as Σ_{2}^{p}, with signs of its own.
private func spelledOut(_ s: String) -> [Character] {
    var out: [Character] = []
    // The kind of the group that is open, if any.
    var open: Character?
    var before: Character = " "
    // Whether the raised characters stand alone, as a footnote's number does.
    var alone = false
    for c in s {
        let kind = raised[c] != nil ? up : lowered[c] != nil ? down : nil
        if raised[before] == nil && lowered[before] == nil { alone = before.isWhitespace }
        before = c
        if open != nil && open != kind {
            out.append("}")
            open = nil
        }
        guard let kind, !alone, let plain = raised[c] ?? lowered[c] else {
            out.append(c)
            continue
        }
        if open == nil {
            out += [kind, "{"]
            open = kind
        }
        out.append(plain)
    }
    if open != nil { out.append("}") }
    return out
}

/// What an exponent of a number takes its brackets along with: `2^O(n)`.
private let growth: Set<String> = ["O", "o", "Ω", "ω", "Θ", "Õ", "poly", "polylog", "exp", "log"]

/// Where the bracket at `i` closes.
private func closing(_ chars: [Character], _ i: Int) -> Int? {
    let open = chars[i], close: Character = open == "{" ? "}" : ")"
    var depth = 0
    for j in i..<chars.count {
        if chars[j] == open { depth += 1 } else if chars[j] == close { depth -= 1 }
        if depth == 0 { return j }
    }
    return nil
}

private func scripts(_ chars: [Character], prose: Bool, names: Bool) -> [ScriptPart] {
    var out: [ScriptPart] = []
    var text = ""
    var i = 0
    while i < chars.count {
        let c = chars[i]
        let prev: Character = i > 0 ? chars[i - 1] : " "
        let sup = c == up || c == "^", sub = c == down || (c == "_" && !names)
        if sup || sub, i + 1 < chars.count, !prev.isWhitespace {
            var body: [Character]?
            var end = i + 1
            if chars[i + 1] == "{" {
                if let close = closing(chars, i + 1) {
                    body = Array(chars[(i + 2)..<close])
                    end = close + 1
                }
            } else if sup, chars[i + 1] == "(", let close = closing(chars, i + 1) {
                // The brackets of `g^(ab)` only hold it together; those of
                // `x^(i)` belong to the index.
                body = Array(close - i > 3 ? chars[(i + 2)..<close] : chars[(i + 1)...close])
                end = close + 1
            } else {
                var j = i + 1
                let signed = chars[j] == "+" || chars[j] == "-"
                if signed || (sup && chars[j] == "#") { j += 1 }
                let start = j
                while j < chars.count && (chars[j].isLetter || chars[j].isNumber || chars[j] == "′" || chars[j] == "*") { j += 1 }
                let isName = prose && sub && j - start > 2 && text.reversed().prefix(while: \.isLetter).count > 2
                // A sign on its own is one too, as in `f^+`, but not in `x^-y`.
                let sign = signed && sup && (j == chars.count || !"([{\\".contains(chars[j]))
                if sup, prev.isNumber, j < chars.count, chars[j] == "(", growth.contains(String(chars[start..<j])), let close = closing(chars, j) {
                    j = close + 1
                }
                if (j > start && !isName) || (j == start && sign) {
                    body = Array(chars[(i + 1)..<j])
                    end = j
                }
            }
            if let body, !body.isEmpty {
                if !text.isEmpty { out.append(.text(text)) }
                text = ""
                out.append(.script(sup: sup, body: scripts(body, prose: prose, names: names)))
                i = end
                continue
            }
        }
        text.append(c)
        i += 1
    }
    if !text.isEmpty { out.append(.text(text)) }
    return out
}

/// How a statement of a paper stands: `ok` (known, or its bounds add up),
/// `bad` (ruled out, or the bound does not add up), `open`, or nothing.
public struct Verdict: Equatable, Sendable {
    public enum Class: String, Sendable { case ok, bad, open, none }
    public let cls: Class
    public let word: String

    public init(cls: Class, word: String) {
        self.cls = cls
        self.word = word
    }

    public static let none = Verdict(cls: .none, word: "")

    /// The verdict on statement `id` of a paper analysis.
    public static func of(_ analysis: JSON, _ id: String) -> Verdict {
        let report = analysis["claims"].array.first { $0["claim"]["element"].string == id }
        let sketch = analysis["game_sketches"].array.first { $0["element"].string == id }
        let statuses = report?["checks"].array.compactMap { $0["status"].string } ?? []
        let holds = sketch?["check"]["claim_holds"]
        if statuses.contains("separated") || holds?.bool == false {
            return Verdict(cls: .bad, word: statuses.contains("separated") ? "ruled out" : "bound does not add up")
        }
        if statuses.contains("known") || holds?.bool == true {
            return Verdict(cls: .ok, word: statuses.contains("known") ? "known" : "bounds add up")
        }
        if statuses.contains("open") { return Verdict(cls: .open, word: "open") }
        return .none
    }

    public var symbol: String {
        switch cls {
        case .ok: return "✓"
        case .bad: return "✗"
        case .open: return "?"
        case .none: return ""
        }
    }
}

/// A passage of a PDF tied to the formal source that corresponds to it.
/// Kept next to the PDF in `paper.pdf.links.json`; bundles in the
/// formal-companion overlay format are read as well.
public struct PaperLink: Identifiable, Equatable, Sendable {
    public struct Target: Equatable, Sendable {
        public var type: String
        /// A file of the workspace, or...
        public var path: String?
        /// ...an address, pinned to a revision where possible.
        public var href: String?
        public var lines: ClosedRange<Int>?
        public var declaration: String?
        public var snippet: String?

        public init(type: String, path: String? = nil, href: String? = nil, lines: ClosedRange<Int>? = nil, declaration: String? = nil, snippet: String? = nil) {
            self.type = type
            self.path = path
            self.href = href
            self.lines = lines
            self.declaration = declaration
            self.snippet = snippet
        }
    }

    public struct Subject: Equatable, Sendable {
        /// 1-based.
        public var page: Int
        /// x, y, width, height as fractions of the page, from its top left.
        public var rect: [Double]
        /// One quadrilateral per line: x1 y1 x2 y2 x3 y3 x4 y4, same units.
        public var quads: [[Double]]
        public var text: String

        public init(page: Int, rect: [Double], quads: [[Double]], text: String) {
            self.page = page
            self.rect = rect
            self.quads = quads
            self.text = text
        }
    }

    public var id: String
    public var kind: String
    /// `formalized`, `partial`, `stated` (statement only) or `missing`.
    public var status: String
    /// `exactMatch`, `closeMatch` or `broadMatch`.
    public var relation: String
    public var subject: Subject
    public var object: [Target]
    public var note: String?

    public init(id: String, kind: String, status: String, relation: String, subject: Subject, object: [Target], note: String? = nil) {
        self.id = id
        self.kind = kind
        self.status = status
        self.relation = relation
        self.subject = subject
        self.object = object
        self.note = note
    }

    public static let statusWords: [String: String] = [
        "formalized": "formalized", "partial": "partly formalized", "stated": "statement only", "missing": "not formalized",
    ]

    public var statusWord: String { PaperLink.statusWords[status] ?? status }

    public var verdictClass: Verdict.Class {
        status == "formalized" ? .ok : status == "missing" ? .bad : .open
    }

    /// Reads Kurt's own link files and formal-companion overlay bundles.
    public static func parse(_ data: JSON) -> [PaperLink] {
        var out: [PaperLink] = []
        for entry in data["annotations"].array {
            let a = entry["annotation"].isNull ? entry : entry["annotation"]
            let subjects = a["subject"]
            let subj: JSON = {
                if case .array(let list) = subjects { return list.first { $0["type"].string == "pdf" } ?? list.first ?? .null }
                return subjects
            }()
            let loc = subj["location"].isNull ? subj : subj["location"]
            guard let page = loc["page"].int, page > 0, !loc["rect"].array.isEmpty else { continue }
            let rect = loc["rect"].array.compactMap(\.double)
            let quadSource = subj["quads"].isNull ? subj["extensions"]["quads"] : subj["quads"]
            let quads = quadSource.array.map { $0.array.compactMap(\.double) }.filter { $0.count == 8 }
            let objects: [JSON] = {
                if case .array(let list) = a["object"] { return list }
                return a["object"].isNull ? [] : [a["object"]]
            }()
            let targets = objects.map { o -> Target in
                var lines: ClosedRange<Int>?
                let l = o["lines"].isNull ? o["location"]["lines"] : o["lines"]
                if let first = l[0].int {
                    let last = l[1].int ?? first
                    lines = min(first, last)...max(first, last)
                } else if let frag = o["destination"]["fragment"].string,
                          let m = frag.range(of: #"L(\d+)(-L(\d+))?"#, options: .regularExpression) {
                    let nums = frag[m].split(whereSeparator: { !$0.isNumber }).compactMap { Int($0) }
                    if let first = nums.first { lines = first...max(first, nums.last ?? first) }
                }
                let decl = o["declaration"]["id"].string ?? o["declaration"].string
                let snippet = o["snippet"]["text"].string ?? o["snippet"].string
                return Target(type: o["type"].string ?? "source", path: o["path"].string,
                              href: o["href"].string ?? o["destination"]["href"].string ?? o["uri"].string,
                              lines: lines, declaration: decl, snippet: snippet)
            }
            out.append(PaperLink(
                id: a["id"].string ?? "link-\(out.count)",
                kind: a["kind"].string ?? "proof_step",
                status: a["status"].string ?? "formalized",
                relation: a["relation"].string ?? "exactMatch",
                subject: Subject(page: page, rect: rect, quads: quads, text: subj["text"].string ?? subj["title"].string ?? ""),
                object: targets,
                note: a["note"].string
            ))
        }
        return out
    }

    /// The file Kurt writes for these links.
    public static func document(_ links: [PaperLink], source: String) -> JSON {
        let annotations: [JSON] = links.map { l in
            var subject: [String: JSON] = [
                "page": .number(Double(l.subject.page)),
                "rect": .array(l.subject.rect.map { .number($0) }),
                "text": .string(l.subject.text),
            ]
            if !l.subject.quads.isEmpty { subject["quads"] = .array(l.subject.quads.map { .array($0.map { .number($0) }) }) }
            var a: [String: JSON] = [
                "id": .string(l.id), "kind": .string(l.kind), "status": .string(l.status), "relation": .string(l.relation),
                "subject": .object(subject),
                "object": .array(l.object.map { o in
                    var t: [String: JSON] = ["type": .string(o.type)]
                    if let p = o.path { t["path"] = .string(p) }
                    if let h = o.href { t["href"] = .string(h) }
                    if let r = o.lines { t["lines"] = [.number(Double(r.lowerBound)), .number(Double(r.upperBound))] }
                    if let d = o.declaration { t["declaration"] = .string(d) }
                    if let s = o.snippet { t["snippet"] = .string(s) }
                    return .object(t)
                }),
            ]
            if let n = l.note { a["note"] = .string(n) }
            return .object(a)
        }
        return ["schema": "kurt/links", "schema_version": 1, "source": .string(source), "annotations": .array(annotations)]
    }
}
