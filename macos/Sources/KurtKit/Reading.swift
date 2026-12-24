import Foundation

/// How a statement is established in its paper. It says what the paper
/// does, not whether what it does is right.
public enum Footing: String, CaseIterable, Sendable {
    case defined, proved, cited, assumed, sketched, unproved

    /// A word for it, amber where a careful reader would stop.
    public var verdict: Verdict {
        switch self {
        case .defined: return Verdict(cls: .none, word: "defined")
        case .proved: return Verdict(cls: .none, word: "proof given")
        case .cited: return Verdict(cls: .none, word: "cited")
        case .assumed: return Verdict(cls: .open, word: "assumed")
        case .sketched: return Verdict(cls: .open, word: "sketch only")
        case .unproved: return Verdict(cls: .open, word: "no proof")
        }
    }

    /// "2 with a proof, 1 cited and 1 only sketched", from the counts of a reading.
    public static func summary(_ counts: JSON) -> String {
        let words: [(Footing, String)] = [
            (.proved, "with a proof"), (.cited, "taken from the literature"), (.assumed, "assumed"),
            (.sketched, "only sketched"), (.unproved, "without a proof"),
        ]
        return listed(words.compactMap { f, word in
            let n = counts[f.rawValue].int ?? 0
            return n > 0 ? "\(n) \(word)" : nil
        })
    }
}

/// "a", "a and b", "a, b and c".
public func listed(_ items: [String]) -> String {
    guard let last = items.last, items.count > 1 else { return items.first ?? "" }
    return items.dropLast().joined(separator: ", ") + " and " + last
}

/// Levels of security in words.
public enum Bits {
    /// "127", "80.4".
    public static func text(_ x: Double) -> String {
        let r = (x * 10).rounded() / 10
        return r == r.rounded() ? String(format: "%.0f", r) : String(format: "%.1f", r)
    }

    /// "1 bit", "31.6 bits".
    public static func count(_ x: Double) -> String { "\(text(x)) bit\(text(x) == "1" ? "" : "s")" }

    /// "2^−121.5" for a probability given by its logarithm.
    public static func power(_ log: Double) -> String { "2^" + text(log).replacingOccurrences(of: "-", with: "−") }

    /// How a level that lies `d` bits above a target compares with it.
    public static func margin(_ d: Double, target: Double) -> String {
        let goal = "the target of \(text(target))"
        if abs(d) < 0.05 { return "meets \(goal)" }
        return d > 0 ? "\(count(d)) above \(goal)" : "\(count(-d)) short of \(goal)"
    }
}

/// What the interface says of a close reading of a paper.
public enum ReadingText {
    /// Where a hypothesis enters a proof: "steps 5 and 7", "only through
    /// Lemma 2.4". Steps are counted from 1.
    public static func place(_ hypothesis: JSON, heading: (String) -> String) -> String {
        let steps = hypothesis["steps"].array.compactMap(\.int).map { "\($0 + 1)" }
        let through = hypothesis["through"].strings.map(heading)
        let used = "step\(steps.count == 1 ? "" : "s") \(listed(steps))"
        switch (steps.isEmpty, through.isEmpty) {
        case (false, true): return used
        case (false, false): return "\(used), and through \(listed(through))"
        case (true, false): return "only through \(listed(through))"
        case (true, true): return "not seen in the proof"
        }
    }

    /// Runs of plain words in a sentence of a proof, the longest first: what
    /// is likely to stand in the file exactly so, unlike its formulas.
    public static func needles(_ sentence: String, words least: Int = 3) -> [String] {
        var runs: [[Substring]] = [[]]
        for word in sentence.split(whereSeparator: \.isWhitespace) {
            let bare = word.trimmingCharacters(in: CharacterSet(charactersIn: ",;:.()"))
            let plain = bare.count > 1 && bare.allSatisfy { $0.isLetter && $0.isASCII || $0 == "-" || $0 == "'" } || bare == "a"
            guard plain else {
                runs.append([])
                continue
            }
            if word.first == "(" { runs.append([]) }
            runs[runs.count - 1].append(Substring(word.drop { $0 == "(" }))
            if word.last.map({ ",;:.)".contains($0) }) == true {
                runs[runs.count - 1][runs[runs.count - 1].count - 1] = Substring(bare)
                runs.append([])
            }
        }
        return runs.filter { $0.count >= least }
            .map { $0.joined(separator: " ") }
            .enumerated()
            .sorted { ($1.element.count, $0.offset) < ($0.element.count, $1.offset) }
            .map(\.element)
    }

    /// A pattern for `phrase` that lets lines break between its words.
    public static func pattern(_ phrase: String) -> String {
        phrase.split(separator: " ").map { NSRegularExpression.escapedPattern(for: String($0)) }.joined(separator: #"[\s~]+"#)
    }

    /// Where a phrase stands in a text, whatever its lines and capitals.
    public static func find(_ phrase: String, in text: String) -> Range<String.Index>? {
        phrase.isEmpty ? nil : text.range(of: pattern(phrase), options: [.regularExpression, .caseInsensitive])
    }

    /// Where a heading stands in the text of a page: `Theorem 3.2` at the
    /// start of a line and before a point or a name in brackets, if it does
    /// anywhere, rather than in a sentence that speaks of it; and never in
    /// `Theorem 3.21`.
    public static func heading(_ heading: String, in page: String) -> Range<String.Index>? {
        // Kurt writes quotation marks plainly, a typeset page does not.
        let words = pattern(heading).replacingOccurrences(of: "'", with: "['\u{2019}]")
        guard !words.isEmpty else { return nil }
        let whole = words + #"(?!\.?\d)"#
        let first = #"(?m)^[ \t]*(?:[0-9A-Z][0-9.]*[ \t]+)?"# + whole
        for pattern in [first + #"(?=\s*[.:(\[])"#, first, whole] {
            if let r = page.range(of: pattern, options: [.regularExpression, .caseInsensitive]) { return r }
        }
        return nil
    }

    /// The line, counted from 1, where words of `sentence` stand in the
    /// given lines of a source.
    public static func line(of sentence: String, in source: String, lines: ClosedRange<Int>) -> Int? {
        let all = source.components(separatedBy: "\n")
        guard lines.lowerBound >= 1, lines.lowerBound <= all.count else { return nil }
        let part = all[(lines.lowerBound - 1)..<min(all.count, lines.upperBound)].joined(separator: "\n")
        for phrase in needles(sentence) {
            if let r = find(phrase, in: part) {
                return lines.lowerBound + part[..<r.lowerBound].filter { $0 == "\n" }.count
            }
        }
        return nil
    }

    /// A sentence cut around the words that ask to be believed.
    public static func parts(_ step: JSON) -> (before: String, asserted: String, after: String) {
        let text = step["text"].str
        guard let words = step["asserted"].string, let r = text.range(of: words) else { return (text, "", "") }
        return (String(text[..<r.lowerBound]), String(text[r]), String(text[r.upperBound...]))
    }
}
