import AppKit

/// Colours a source by its language with a handful of patterns: enough to
/// read LaTeX, the `.hop` and `.anb` languages and the formal tools' files.
struct Highlighter {
    struct Rule {
        let regex: NSRegularExpression
        let color: NSColor
        /// The capture group to colour; 0 for the whole match.
        var group: Int = 0
        var italic = false
    }

    let rules: [Rule]

    private static func rx(_ pattern: String, _ options: NSRegularExpression.Options = [.anchorsMatchLines]) -> NSRegularExpression {
        // The patterns are fixed and tested; a typo is a programming error.
        try! NSRegularExpression(pattern: pattern, options: options)
    }

    static func keywords(_ words: [String]) -> String {
        "\\b(" + words.joined(separator: "|") + ")\\b"
    }

    static func forExtension(_ ext: String) -> Highlighter {
        switch ext {
        case "tex", "sty", "cls", "ltx", "dtx", "tikz": return tex
        case "bib": return bib
        case "hop": return hop
        case "anb": return anb
        case "v", "ec", "pv", "ocv", "cv", "sp", "fst", "thy": return ml
        case "lean": return lean
        case "spthy": return tamarin
        case "vp": return verifpal
        case "smt2": return smt
        case "md": return markdown
        case "toml", "yaml", "yml", "json", "kl", "py", "sh", "rs", "c", "h", "js", "ts": return generic
        default: return Highlighter(rules: [])
        }
    }

    static let tex = Highlighter(rules: [
        Rule(regex: rx(#"\\(?:begin|end)\{[^}\n]*\}"#), color: Palette.synKeyword),
        Rule(regex: rx(#"\\[A-Za-z@]+\*?|\\[^A-Za-z@\s]"#), color: Palette.synCommand),
        Rule(regex: rx(#"\\(?:ref|eqref|cref|Cref|autoref|pageref|label|cite[a-zA-Z]*|input|include|includegraphics)\*?(?:\[[^\]\n]*\])*\{([^}\n]*)\}"#), color: Palette.synRef, group: 1),
        Rule(regex: rx(#"\$\$[\s\S]*?\$\$|\\\[[\s\S]*?\\\]|(?<!\\)\$(?:\\.|[^$\\\n])+\$|\\\((?:[\s\S]*?)\\\)"#, []), color: Palette.synMath),
        Rule(regex: rx(#"(?<!\\)%.*$"#), color: Palette.synComment, italic: true),
    ])

    static let bib = Highlighter(rules: [
        Rule(regex: rx(#"@\w+"#), color: Palette.synKeyword),
        Rule(regex: rx(#"^\s*(\w+)\s*="#), color: Palette.synCommand, group: 1),
        Rule(regex: rx(#"\{([^{},\n]+),"#), color: Palette.synRef, group: 1),
        Rule(regex: rx(#"(?<!\\)%.*$"#), color: Palette.synComment, italic: true),
    ])

    static let hop = Highlighter(rules: [
        Rule(regex: rx(keywords(["proof", "game", "hop", "step", "claim", "bound", "by", "assume", "advantage", "param", "let", "reduction", "to", "from", "theorem", "negligible", "with", "where", "adversary", "queries", "assumption", "concrete", "title", "work", "price", "target"])), color: Palette.synKeyword),
        Rule(regex: rx(#"\b(G\d+|H\d+)\b"#), color: Palette.synCommand),
        Rule(regex: rx(#""[^"\n]*""#), color: Palette.synString),
        Rule(regex: rx(#"\b\d+(\.\d+)?\b|\^|2\^-?\w+"#), color: Palette.synMath),
        Rule(regex: rx(#"(//|#).*$"#), color: Palette.synComment, italic: true),
    ])

    static let anb = Highlighter(rules: [
        Rule(regex: rx(keywords(["protocol", "title", "roles", "role", "knowledge", "knows", "authenticate", "secret", "fresh", "public", "private", "secret", "goals", "goal", "authenticates", "agree", "on", "between", "weakly", "strongly", "secrecy", "of", "aenc", "senc", "sign", "pk", "sk", "h", "mac", "exp", "dh"])), color: Palette.synKeyword),
        Rule(regex: rx(#"^\s*\w+\s*->\s*\w+"#), color: Palette.synCommand),
        Rule(regex: rx(#""[^"\n]*""#), color: Palette.synString),
        Rule(regex: rx(#"(//|#).*$"#), color: Palette.synComment, italic: true),
    ])

    static let ml = Highlighter(rules: [
        Rule(regex: rx(keywords(["Theorem", "Lemma", "Proof", "Qed", "Defined", "Definition", "Fixpoint", "Inductive", "Require", "Import", "Section", "End", "Variable", "Hypothesis", "forall", "exists", "fun", "match", "with", "let", "in", "if", "then", "else", "module", "type", "op", "axiom", "lemma", "proof", "qed", "equiv", "hoare", "phoare", "proc", "var", "return", "while", "process", "query", "event", "free", "const", "fun", "reduc", "new", "out", "theory", "imports", "begin", "end", "by", "apply", "using", "assumes", "shows", "val", "open", "rec", "and", "or", "not"])), color: Palette.synKeyword),
        Rule(regex: rx(#""[^"\n]*""#), color: Palette.synString),
        Rule(regex: rx(#"\(\*[\s\S]*?\*\)"#, []), color: Palette.synComment, italic: true),
        Rule(regex: rx(#"//.*$"#), color: Palette.synComment, italic: true),
    ])

    static let lean = Highlighter(rules: [
        Rule(regex: rx(keywords(["theorem", "lemma", "def", "structure", "class", "instance", "inductive", "where", "by", "fun", "have", "show", "from", "import", "open", "namespace", "section", "end", "variable", "example", "calc", "let", "match", "with", "if", "then", "else", "sorry", "noncomputable", "abbrev", "at", "simp", "exact", "intro", "apply", "rw"])), color: Palette.synKeyword),
        Rule(regex: rx(#""[^"\n]*""#), color: Palette.synString),
        Rule(regex: rx(#"/-[\s\S]*?-/"#, []), color: Palette.synComment, italic: true),
        Rule(regex: rx(#"--.*$"#), color: Palette.synComment, italic: true),
    ])

    static let tamarin = Highlighter(rules: [
        Rule(regex: rx(keywords(["theory", "begin", "end", "builtins", "functions", "equations", "rule", "lemma", "restriction", "let", "in", "All", "Ex", "exists-trace", "all-traces", "Fr", "In", "Out", "K"])), color: Palette.synKeyword),
        Rule(regex: rx(#"'[^'\n]*'"#), color: Palette.synString),
        Rule(regex: rx(#"/\*[\s\S]*?\*/"#, []), color: Palette.synComment, italic: true),
        Rule(regex: rx(#"//.*$"#), color: Palette.synComment, italic: true),
    ])

    static let verifpal = Highlighter(rules: [
        Rule(regex: rx(keywords(["attacker", "principal", "knows", "generates", "leaks", "queries", "confidentiality", "authentication", "freshness", "unlinkability", "private", "public", "password", "active", "passive"])), color: Palette.synKeyword),
        Rule(regex: rx(#"\b[A-Z_]+\b(?=\()"#), color: Palette.synCommand),
        Rule(regex: rx(#"//.*$"#), color: Palette.synComment, italic: true),
    ])

    static let smt = Highlighter(rules: [
        Rule(regex: rx(#"\((declare-[a-z]+|define-[a-z]+|assert|check-sat|get-model|set-logic|set-option|push|pop|forall|exists|let)\b"#), color: Palette.synKeyword, group: 1),
        Rule(regex: rx(#"\b\d+(\.\d+)?\b"#), color: Palette.synMath),
        Rule(regex: rx(#";.*$"#), color: Palette.synComment, italic: true),
    ])

    static let markdown = Highlighter(rules: [
        Rule(regex: rx(#"^#{1,6} .*$"#), color: Palette.synKeyword),
        Rule(regex: rx(#"`[^`\n]+`"#), color: Palette.synMath),
        Rule(regex: rx(#"\[[^\]\n]+\]\([^)\n]+\)"#), color: Palette.synRef),
    ])

    static let generic = Highlighter(rules: [
        Rule(regex: rx(#""(?:\\.|[^"\\\n])*""#), color: Palette.synString),
        Rule(regex: rx(#"\b\d+(\.\d+)?\b"#), color: Palette.synMath),
        Rule(regex: rx(#"(#|//).*$"#), color: Palette.synComment, italic: true),
    ])

    /// Colours `text` with temporary attributes of the layout manager, so
    /// that colouring touches neither the text nor its undo history.
    func apply(to layoutManager: NSLayoutManager, text: NSString, range: NSRange, italic: NSFont) {
        layoutManager.removeTemporaryAttribute(.foregroundColor, forCharacterRange: range)
        layoutManager.removeTemporaryAttribute(.font, forCharacterRange: range)
        let s = text as String
        for rule in rules {
            rule.regex.enumerateMatches(in: s, options: [], range: range) { m, _, _ in
                guard let m else { return }
                let r = m.range(at: rule.group)
                guard r.location != NSNotFound, r.length > 0 else { return }
                layoutManager.addTemporaryAttribute(.foregroundColor, value: rule.color, forCharacterRange: r)
                if rule.italic { layoutManager.addTemporaryAttribute(.font, value: italic, forCharacterRange: r) }
            }
        }
    }
}
