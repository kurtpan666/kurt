//! Structural decomposition of a paper's text: title, authors, abstract,
//! sections, numbered environments (definitions, theorems, lemmas, ...),
//! proofs, cross-references, citations and the bibliography.

use std::collections::{BTreeSet, HashMap};
use std::sync::LazyLock;

use regex::Regex;
use serde::Serialize;

use crate::layout::{APART, ASIDE, END};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ElementKind {
    Definition,
    Theorem,
    Lemma,
    Corollary,
    Proposition,
    Claim,
    Assumption,
    Conjecture,
    Construction,
    Protocol,
    Algorithm,
    Remark,
    Example,
    Fact,
    Observation,
    Notation,
    Problem,
    Game,
    Experiment,
    Hybrid,
    Figure,
    Table,
}

impl ElementKind {
    pub fn from_word(w: &str) -> Option<ElementKind> {
        let w = w.trim_end_matches('.').to_ascii_lowercase();
        let w = w.trim_end_matches('s');
        Some(match w {
            "definition" | "def" | "defn" => ElementKind::Definition,
            "theorem" | "thm" => ElementKind::Theorem,
            "lemma" | "lem" => ElementKind::Lemma,
            "corollary" | "cor" | "corollarie" => ElementKind::Corollary,
            "proposition" | "prop" => ElementKind::Proposition,
            "claim" => ElementKind::Claim,
            "assumption" => ElementKind::Assumption,
            "conjecture" => ElementKind::Conjecture,
            "construction" => ElementKind::Construction,
            "protocol" => ElementKind::Protocol,
            "algorithm" => ElementKind::Algorithm,
            "remark" => ElementKind::Remark,
            "example" => ElementKind::Example,
            "fact" => ElementKind::Fact,
            "observation" => ElementKind::Observation,
            "notation" => ElementKind::Notation,
            "problem" => ElementKind::Problem,
            "game" => ElementKind::Game,
            "experiment" => ElementKind::Experiment,
            "hybrid" => ElementKind::Hybrid,
            "figure" | "fig" => ElementKind::Figure,
            "table" => ElementKind::Table,
            _ => return None,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            ElementKind::Definition => "definition",
            ElementKind::Theorem => "theorem",
            ElementKind::Lemma => "lemma",
            ElementKind::Corollary => "corollary",
            ElementKind::Proposition => "proposition",
            ElementKind::Claim => "claim",
            ElementKind::Assumption => "assumption",
            ElementKind::Conjecture => "conjecture",
            ElementKind::Construction => "construction",
            ElementKind::Protocol => "protocol",
            ElementKind::Algorithm => "algorithm",
            ElementKind::Remark => "remark",
            ElementKind::Example => "example",
            ElementKind::Fact => "fact",
            ElementKind::Observation => "observation",
            ElementKind::Notation => "notation",
            ElementKind::Problem => "problem",
            ElementKind::Game => "game",
            ElementKind::Experiment => "experiment",
            ElementKind::Hybrid => "hybrid",
            ElementKind::Figure => "figure",
            ElementKind::Table => "table",
        }
    }

    pub fn label(self) -> String {
        let s = self.as_str();
        let mut c = s.chars();
        c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
    }

    /// Statements that are proven.
    pub fn is_provable(self) -> bool {
        matches!(
            self,
            ElementKind::Theorem
                | ElementKind::Lemma
                | ElementKind::Corollary
                | ElementKind::Proposition
                | ElementKind::Claim
        )
    }
}

/// Where something is in LaTeX sources: a file (an index into the
/// analysis' `files`) and 1-based lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Anchor {
    pub file: u32,
    pub line: u32,
    pub end_line: u32,
}

#[derive(Clone, Debug, Serialize)]
pub struct Section {
    pub number: String,
    pub title: String,
    /// The page in a PDF; 0 for LaTeX sources.
    pub page: usize,
    /// 1 for sections, 2 for subsections, and so on.
    pub level: u8,
    /// Grows from each section and statement of a PDF to the next one in the
    /// text; 0 for LaTeX sources, whose outline the parser gives.
    pub order: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anchor: Option<Anchor>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ProofBlock {
    pub page: usize,
    pub end_page: usize,
    pub text: String,
    pub qed: bool,
    pub sketch: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anchor: Option<Anchor>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Element {
    pub id: String,
    pub kind: ElementKind,
    pub number: String,
    pub title: Option<String>,
    pub page: usize,
    /// Its place among the sections and statements, as in [`Section`].
    pub order: usize,
    pub section: Option<String>,
    pub statement: String,
    pub proof: Option<ProofBlock>,
    /// Ids of elements this one refers to (statement and proof).
    pub refs: Vec<String>,
    pub section_refs: Vec<String>,
    pub citations: Vec<String>,
    /// LaTeX sources only: where the statement is, and its `\label`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anchor: Option<Anchor>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

impl Element {
    pub fn heading(&self) -> String {
        match &self.title {
            Some(t) => format!("{} {} ({t})", self.kind.label(), self.number),
            None => format!("{} {}", self.kind.label(), self.number),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct BibEntry {
    pub key: String,
    pub text: String,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Structure {
    pub title: String,
    pub authors: Vec<String>,
    pub abstract_text: String,
    pub sections: Vec<Section>,
    pub elements: Vec<Element>,
    pub bibliography: Vec<BibEntry>,
    pub words: usize,
    /// Normalised page texts (after header/footer removal).
    #[serde(skip)]
    pub pages: Vec<String>,
}

/// The numbers of statements: `3`, `3.2`, `A.1`, and `II.4` or `II-B.4`.
const NUMBER: &str = r"(?:[IVXL]{1,7}(?:-[A-Z])?(?:\.\d+)+|[A-Z](?:\.\d+)+[a-z]?|[A-Z]?\d+(?:\.\d+)*[a-z]?)";

/// A regular expression in which `NUMBER` stands for the number of a statement.
fn pattern(s: &str) -> Regex {
    Regex::new(&s.replace("NUMBER", NUMBER)).expect("valid regex")
}

static ENV: LazyLock<Regex> = LazyLock::new(|| {
    const KINDS: &str = "Definition|Theorem|Lemma|Corollary|Proposition|Claim|Assumption|Conjecture|Construction|Protocol|Algorithm|Remark|Example|Fact|Observation|Notation|Problem|Game|Experiment|Hybrid|Figure|Fig\\.|Table";
    pattern(&format!(
        r"^(?P<kind>{KINDS}|{})\s+(?P<num>NUMBER)\s*(?:\((?P<title>(?:[^()]|\([^()]*\)){{1,200}})\))?\s*(?P<sep>[.:]|$)\s*(?P<rest>.*)$",
        KINDS.to_uppercase()
    ))
});

/// A heading without a full stop: `Theorem 1 Let …`.
static BARE_ENV: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"^(?P<kind>Definition|Theorem|Lemma|Corollary|Proposition|Claim|Assumption|Conjecture|Construction|Remark|Example|Fact)\s+(?P<num>NUMBER)\s*(?:\((?P<title>(?:[^()]|\([^()]*\)){1,200})\))?(?P<sep>)\s+(?P<rest>\p{Lu}.*)$",
    )
});

/// The first line of a heading whose title goes on in the next line.
static OPEN_ENV: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)^(?:Definition|Theorem|Lemma|Corollary|Proposition|Claim|Assumption|Conjecture|Construction|Protocol|Remark|Example|Fact|Observation|Problem|Proof)\b(?:\s+NUMBER)?[^.:]{0,20}\(",
    )
});

static PROOF: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"^(?P<kw>(?:Proof|PROOF)(?:\s*\(?(?:[Ss]\s?k\s?e\s?t\s?c\s?h|[Ii]dea|[Oo]verview|[Oo]utline)\)?)?)(?:\s*\((?:[Pp]roof|[Aa] |[Tt]he |[A-Z][a-z])[^()]{0,80}\)|\s+\(?(?:of|for)\s+(?:(?P<target>(?:Theorem|Lemma|Claim|Corollary|Proposition)\s+NUMBER)|the\s)(?:[^.:]|\.\d){0,90})?\s*[.:]\s*(?P<rest>.*)$",
    )
});

static SECTION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?P<num>\d{1,2}(?:\.\d{1,2}){0,3}|[A-H](?:\.\d{1,2}){0,3})\.?\s+(?P<title>[A-Z][^=≤≥<>]{1,78})$")
        .expect("valid regex")
});

static UNNUMBERED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\p{Lu}(?i:ntroduction|reliminaries|onclusions?|iscussion|cknowledge?ments?|eferences|ibliography|ppendix(?:\s+[A-H])?|elated work|ur contributions?|echnical overview)\.?$")
        .expect("valid regex")
});

static CONTENTS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:Contents|CONTENTS|Table of [Cc]ontents|TABLE OF CONTENTS)$").expect("valid regex")
});

/// What follows an abstract on the first page of some styles.
static KEYWORDS_LINE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?i:key\s?words|index terms|ccs concepts|acm reference format)\b").expect("valid regex")
});

static XREF: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"\b(?:(?P<part>Sections?|Secs?\.|Appendix|Appendices)\s*~?\s*(?P<parts>(?:NUMBER|[IVXL]+(?:-[A-Z])?|[A-Z])\b(?:\s*(?:,|and|&|–|-|to|or)\s*(?:NUMBER|[IVXL]+(?:-[A-Z])?|[A-Z])\b)*)|(?P<kind>Theorems?|Thms?\.|Lemmas?|Lems?\.|Definitions?|Defs?\.|Corollar(?:y|ies)|Cors?\.|Propositions?|Props?\.|Claims?|Assumptions?|Constructions?|Protocols?|Algorithms?|Figures?|Figs?\.|Games?|Hybrids?)\s*~?\s*(?P<nums>NUMBER(?:\s*(?:,|and|&|–|-|to|or)\s*NUMBER)*))",
    )
});

static NUM: LazyLock<Regex> = LazyLock::new(|| pattern(r"NUMBER|\b[IVXL]+(?:-[A-Z])?\b|\b[A-Z]\b"));

/// The number of a formula at the end of its line.
static EQUATION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\t\((?:[A-Z]\.?|[IVXL]+\.)?\d{1,3}(?:\.\d{1,3})*[a-z]?\)$").expect("valid regex"));

static CITE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[([^\[\]\n]{1,80})\]").expect("valid regex"));

static CITE_KEY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:[A-Z][A-Za-z]{0,10}\+?\d{2}[a-z]?|\d{1,3})$").expect("valid regex"));

static BIB_ENTRY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:\[(?P<key>[^\]]{1,20})\]|(?P<num>\d{1,3})\.)\s+(?P<rest>.+)$").expect("valid regex")
});

fn is_qed_line(l: &str) -> bool {
    let t = l.trim();
    t.ends_with('□')
        || t.ends_with('■')
        || t.ends_with('∎')
        || t.ends_with("⊓⊔")
        || t.ends_with("⊓ ⊔")
        || t.ends_with("⊔⊓")
        || t.ends_with("⊔ ⊓")
        || t == "ut"
        || t == "u t"
        || t.eq_ignore_ascii_case("qed")
        || t.ends_with("Q.E.D.")
}

static SPACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[ \t]{2,}").expect("valid regex"));

/// Structural keywords that some extractors split after the first letter
/// ("D efinition"), because the capital is positioned separately.
const KEYWORDS: [&str; 22] = [
    "Abstract",
    "Definition",
    "Theorem",
    "Lemma",
    "Corollary",
    "Proposition",
    "Claim",
    "Assumption",
    "Conjecture",
    "Construction",
    "Protocol",
    "Algorithm",
    "Remark",
    "Example",
    "Proof",
    "Introduction",
    "Preliminaries",
    "References",
    "Bibliography",
    "Conclusion",
    "Appendix",
    "Experiment",
];

static SPLIT_KEYWORD: LazyLock<Regex> = LazyLock::new(|| {
    let alts: Vec<String> = KEYWORDS.iter().map(|k| format!("{} {}", &k[..1], &k[1..])).collect();
    Regex::new(&format!(r"\b(?:{})\b", alts.join("|"))).expect("valid regex")
});

/// Repairs common extraction artefacts on one line.
fn repair_line(l: &str) -> String {
    if l.contains(END) {
        return END.to_string();
    }
    let l = SPACES.replace_all(l.trim_end(), " ");
    SPLIT_KEYWORD.replace_all(&l, |c: &regex::Captures<'_>| c[0].replacen(' ', "", 1)).into_owned()
}

/// How often each word occurs, and each compound such as `one-way`.
struct Vocabulary(HashMap<String, usize>);

impl Vocabulary {
    fn of(pages: &[Vec<String>]) -> Vocabulary {
        static WORD: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"\p{Alphabetic}+(?:-\p{Alphabetic}+)*").expect("valid regex"));
        let mut counts = HashMap::new();
        // The halves of a broken word are no words.
        let mut broken = false;
        for l in pages.iter().flatten().filter(|l| !l.trim().is_empty()) {
            let half = std::mem::replace(&mut broken, l.ends_with('-'));
            let end = if broken { l.len() - 1 } else { usize::MAX };
            for (k, w) in WORD.find_iter(l).enumerate() {
                if !(half && k == 0) && w.end() < end {
                    *counts.entry(w.as_str().to_lowercase()).or_default() += 1;
                }
            }
        }
        Vocabulary(counts)
    }
    fn count(&self, w: &str) -> usize {
        self.0.get(w).copied().unwrap_or(0)
    }
    /// Whether the hyphen that ends a line belongs to the word: `one-` and
    /// `way`, but not `algo-` and `rithm`.
    fn compound(&self, before: &str, after: &str) -> bool {
        let tail = |c: char| !(c.is_alphabetic() || c == '-');
        let a = before.trim_end_matches('-').rsplit(tail).next().unwrap_or("").to_lowercase();
        let b = after.split(tail).next().unwrap_or("").to_lowercase();
        // `x-axis`, `n-bit`: no word is broken after its first letter.
        if a.chars().count() == 1 {
            return true;
        }
        let (whole, split) = (self.count(&format!("{a}{b}")), self.count(&format!("{a}-{b}")));
        if whole != split {
            return split > whole;
        }
        const FIRST: [&str; 18] = [
            "black", "code", "constant", "group", "hash", "high", "key", "lattice", "log", "low", "one", "pairing",
            "post", "public", "round", "secret", "well", "zero",
        ];
        FIRST.contains(&a.as_str()) || (a.len() > 3 && b.len() > 3 && self.count(&a) > 0 && self.count(&b) > 0)
    }
}

/// Splits pages into lines, joins hyphenated words, drops page numbers and
/// running headers.
fn preprocess(pages: &[String]) -> Vec<(usize, String)> {
    let norm: Vec<Vec<String>> =
        pages.iter().map(|p| kurt_kb::normalize(p).lines().map(repair_line).collect()).collect();
    // Running headers and footers: identical short lines on many pages.
    let mut counts: HashMap<String, usize> = HashMap::new();
    for page in &norm {
        let uniq: BTreeSet<&String> = page.iter().filter(|l| !l.trim().is_empty() && l.len() < 100).collect();
        for l in uniq {
            *counts.entry(l.trim().to_string()).or_default() += 1;
        }
    }
    // The box that ends a proof is on many pages, too.
    let repeated = |l: &str| {
        norm.len() >= 3
            && counts.get(l.trim()).copied().unwrap_or(0) * 2 >= norm.len()
            && l.chars().any(char::is_alphanumeric)
    };

    let vocabulary = Vocabulary::of(&norm);
    let mut out: Vec<(usize, String)> = Vec::new();
    for (pi, page) in norm.iter().enumerate() {
        for l in page.iter().filter(|l| !l.starts_with(ASIDE)) {
            let t = l.trim();
            if !t.is_empty() && (t.chars().all(|c| c.is_ascii_digit()) || repeated(t)) {
                continue;
            }
            // Join "algo-" + "rithm".
            if let Some((_, prev)) = out.last_mut()
                && prev.ends_with('-')
                && prev.len() > 1
                && prev[..prev.len() - 1].chars().next_back().is_some_and(|c| c.is_lowercase())
                && t.chars().next().is_some_and(|c| c.is_lowercase())
            {
                if !vocabulary.compound(prev, t) {
                    prev.pop();
                }
                prev.push_str(t);
                continue;
            }
            out.push((pi + 1, if l.contains(END) { l.clone() } else { t.to_string() }));
        }
    }
    out
}

/// Figures and the like stand wherever there is room for them.
fn floats(kind: ElementKind) -> bool {
    matches!(kind, ElementKind::Figure | ElementKind::Table | ElementKind::Algorithm)
}

/// Whether a line behind a gap goes on with the text before it: that ends in
/// the middle of a sentence (a formula was set apart, a page came to its
/// end), or the line is an item of a list.
fn goes_on(text: &str, line: &str) -> bool {
    static ITEM: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(?:\d{1,2}[.)]|\(?[0-9a-z]{1,4}\)|[•∗–‣◦▪])\s").expect("valid regex"));
    let text = text.trim_end();
    let done = text.ends_with(['.', '!', '?', '□', '■']) || text.ends_with(".)") || text.ends_with(".\"");
    !done || line.chars().next().is_some_and(char::is_lowercase) || ITEM.is_match(line)
}

/// Where the table of contents below line `from` ends. Its entries end in
/// the number of a page, or name a heading that comes again.
fn contents_end(lines: &[(usize, String)], from: usize) -> usize {
    static ENTRY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\s.]\d{1,3}$|(?:\s?\.){3,}$").expect("valid regex"));
    static NUMBERED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:\d{1,2}(?:\.\d{1,2})*|[A-Z](?:\.\d{1,2})*|[IVXL]+(?:-[A-Z])?)\.?\s+").expect("valid regex")
    });
    let title = |l: &str| -> String {
        let l = NUMBERED.replace(l.trim(), "");
        let l = l.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.' || c.is_whitespace());
        l.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
    };
    let titles: Vec<String> = lines[from + 1..].iter().map(|l| title(&l.1)).collect();
    let last: HashMap<&str, usize> = titles.iter().enumerate().map(|(i, t)| (t.as_str(), i)).collect();
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let (mut end, mut others) = (from + 1, 0);
    for (i, t) in titles.iter().enumerate().filter(|(_, t)| !t.is_empty()) {
        // The heading itself, at last.
        if !seen.insert(t) {
            break;
        }
        if ENTRY.is_match(lines[from + 1 + i].1.trim()) || (t.len() > 3 && last[t.as_str()] > i) {
            (end, others) = (from + 2 + i, 0);
        } else {
            others += 1;
            if others > 2 {
                break;
            }
        }
    }
    end
}

/// Sections numbered I, II, … with parts A, B, …, as IEEE's style has them.
#[derive(Default)]
struct Numerals {
    sections: usize,
    parts: usize,
}

impl Numerals {
    fn roman(mut n: usize) -> String {
        const VALUES: [(usize, &str); 7] = [(50, "L"), (40, "XL"), (10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I")];
        let mut out = String::new();
        for (v, s) in VALUES {
            while n >= v {
                out.push_str(s);
                n -= v;
            }
        }
        out
    }

    /// The number and title of a heading that is next in line.
    fn next(&mut self, line: &str) -> Option<(String, String)> {
        let (num, title) = line.split_once(". ")?;
        let title = title.trim();
        if !title.starts_with(char::is_uppercase) || !looks_like_section(num, title) {
            return None;
        }
        // The first one could be an initial.
        let sure = self.sections > 0 || !title.contains(char::is_lowercase) || title.starts_with("Introduction");
        if num == Self::roman(self.sections + 1) && sure {
            (self.sections, self.parts) = (self.sections + 1, 0);
            return Some((num.to_string(), title.to_string()));
        }
        let part = char::from_u32('A' as u32 + self.parts as u32)?;
        if self.sections > 0 && num.chars().eq([part]) {
            self.parts += 1;
            return Some((format!("{}-{part}", Self::roman(self.sections)), title.to_string()));
        }
        None
    }
}

/// The heading of a statement whose title goes on in the lines below, in one
/// line, and how many lines those are.
fn whole_heading(lines: &[(usize, String)], idx: usize) -> Option<(String, usize)> {
    let open = |t: &str| t.matches('(').count() > t.matches(')').count();
    let mut t = lines[idx].1.trim().to_string();
    if !open(&t) || !OPEN_ENV.is_match(&t) {
        return None;
    }
    for (k, (_, l)) in lines[idx + 1..].iter().take(3).enumerate() {
        if l.trim().is_empty() || l.contains(END) {
            return None;
        }
        t.push(' ');
        t.push_str(l.trim());
        if !open(&t) {
            return Some((t, k + 1));
        }
    }
    None
}

/// Whether a line ends in the middle of a phrase: "... follows from".
fn expects_more(line: &str) -> bool {
    const LINKS: [&str; 22] = [
        "a", "and", "as", "both", "by", "for", "from", "in", "into", "is", "like", "of", "on", "or", "see", "than",
        "that", "the", "then", "to", "via", "with",
    ];
    let line = line.trim_end();
    line.ends_with(',') || line.rsplit(' ').next().is_some_and(|w| LINKS.contains(&w))
}

fn looks_like_section(num: &str, title: &str) -> bool {
    let words = title.split_whitespace().count();
    words <= 12
        && !title.ends_with('.')
        && !title.ends_with(',')
        && title.len() <= 80
        && !title.contains("  ")
        && !title.contains(". . .")
        && !(num.chars().all(|c| c.is_ascii_digit()) && num.len() > 2)
}

/// Words of places and of notes on a paper, not of names.
static NO_NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(universi\w*|instit\w*|colleges?|laborator\w*|labs?|inc|ltd|gmbh|corp\w*|company|research\w*|depart\w*|dept|school|facult\w*|cent(?:er|re|rum)|academy|technolog\w*|technion|technische|polytechni\w*|foundation|group|independent|full|version|draft|extended|abstract|preprint|manuscript|contents|introduction|keywords|january|february|march|april|may|june|july|august|september|october|november|december)\b",
    )
    .expect("valid regex")
});

/// The marks that lead from a name to a place or a footnote.
static NAME_MARKS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\^\{[^}]*\}|\^\S|\([^)]*\)|[\d*†‡§¶∗⋆✉]+").expect("valid regex"));

/// The people that a line names, if it begins with one.
fn people(line: &str) -> Vec<String> {
    // A mark comes after a name, and before a place.
    if line.contains('@') || !line.starts_with(char::is_uppercase) {
        return Vec::new();
    }
    let small = [
        "de", "da", "di", "du", "la", "le", "van", "von", "der", "den", "del", "dos", "el", "al", "bin", "ibn", "ter",
        "ten", "zu", "y",
    ];
    let person = |a: &str| {
        let words: Vec<&str> = a.split_whitespace().collect();
        let capital = |w: &&str| w.starts_with(char::is_uppercase) || w.starts_with(['\'', '’', '‘']);
        let shout = |w: &&str| w.chars().filter(|c| c.is_alphabetic()).count() > 2 && !w.contains(char::is_lowercase);
        (2..=6).contains(&words.len())
            && a.len() < 60
            && words.iter().all(|w| capital(w) || small.contains(w))
            // "ETH Zurich", but "ALICE SMITH"
            && (words.iter().all(shout) || !words.iter().any(|w| shout(w) && *w != "III"))
            && !a.contains([':', '/', '"', '“', '='])
            && !NO_NAME.is_match(a)
    };
    let bare = NAME_MARKS.replace_all(line, "");
    let mut out = Vec::new();
    for a in bare.split([',', ';', APART]).flat_map(|x| x.split(" and ")).flat_map(|x| x.split(" & ")) {
        let a = a.trim().trim_start_matches("and ").trim_end_matches('.').trim();
        match person(a) {
            true => out.push(a.split_whitespace().collect::<Vec<_>>().join(" ")),
            false if out.is_empty() && !a.is_empty() => return out,
            false => {}
        }
    }
    out
}

/// The authors, from the lines between the title and the text. They come in
/// a line, one per line, or each at the head of a block with a place and an
/// address; TeX sets such blocks side by side, and they are read one after
/// the other.
fn author_names(lines: &[&String]) -> Vec<String> {
    let text = |l: &str| {
        let lower = l.to_lowercase();
        ["abstract", "contents", "keywords", "index terms"].iter().any(|w| lower.starts_with(w))
            || lower.ends_with("introduction")
            || l.split_whitespace().count() > 16
    };
    let front: Vec<&str> = lines.iter().map(|l| l.trim()).take_while(|l| !text(l)).take(80).collect();
    let blocks: Vec<&[&str]> = front.split(|l| l.is_empty()).filter(|b| !b.is_empty()).collect();
    let lines = blocks.iter().enumerate().flat_map(|(i, b)| b.iter().map(move |l| (i, people(l))));
    let mut out: Vec<String> = Vec::new();
    // The names up to the first line that has none.
    let mut last = 0;
    let mut rest = None;
    for (k, (block, names)) in lines.enumerate() {
        match (names.is_empty(), out.is_empty()) {
            (true, true) if k >= 5 => break,
            (true, true) => {}
            (true, false) => {
                rest = Some(block);
                break;
            }
            (false, _) => {
                last = block;
                out.extend(names);
            }
        }
    }
    if let Some(place) = rest {
        // The place stands under the names, or in a block of its own.
        let under = place == last;
        let named = |b: &[&str]| b.iter().take_while(|l| !people(l).is_empty()).count();
        let lines = named(blocks[last]);
        let mut after_names = false;
        for b in &blocks[place + usize::from(under)..] {
            let n = named(b);
            // "Tel Aviv" could be a name as well.
            let take = if under { n.min(lines) } else { n };
            let taken = n > 0 && if under { take < b.len() } else { n == b.len() && !after_names };
            if taken {
                out.extend(b[..take].iter().flat_map(|l| people(l)));
            }
            after_names = taken;
        }
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|a| seen.insert(a.clone()));
    out.truncate(60);
    out
}

pub fn segment(pages: &[String], meta_title: Option<&str>) -> Structure {
    let lines = preprocess(pages);
    // The marks of the layout are no text.
    let plain = |p: &String| kurt_kb::normalize(&p.replace([END, ASIDE], "").replace(APART, " "));
    let mut s = Structure { pages: pages.iter().map(plain).collect(), ..Structure::default() };
    let notes = pages.iter().flat_map(|p| p.lines()).filter(|l| l.starts_with(ASIDE));
    s.words = lines.iter().map(|(_, l)| l.as_str()).chain(notes).map(|l| l.split_whitespace().count()).sum();

    // ------------------------------------------------------------- front matter
    let first_page: Vec<&String> = lines.iter().filter(|(p, _)| *p == 1).map(|(_, l)| l).collect();
    let good_meta = meta_title.map(str::trim).filter(|t| {
        t.len() > 8
            && !t.to_lowercase().starts_with("untitled")
            && !t.ends_with(".dvi")
            && !t.ends_with(".pdf")
            && !t.ends_with(".tex")
    });
    let mut cursor = 0;
    if let Some(t) = good_meta {
        s.title = t.to_string();
        // Skip the title lines in the text: the lines near the top that are
        // part of the title (an arXiv stamp or a running header may come
        // first); without such lines, as many characters as the title has.
        let norm = |x: &str| x.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
        let whole = norm(t);
        let mut last = None;
        for (i, l) in first_page.iter().enumerate().take(20) {
            let n = norm(l);
            if n.chars().filter(|c| c.is_alphabetic()).count() >= 3 && whole.contains(&n) {
                last = Some(i);
            } else if last.is_some() && !n.is_empty() {
                break;
            }
        }
        if let Some(i) = last {
            cursor = i + 1;
        } else {
            while cursor < first_page.len() && !first_page[cursor].chars().any(char::is_alphanumeric) {
                cursor += 1;
            }
            let mut acc = String::new();
            while cursor < first_page.len() && acc.len() < t.len() {
                acc.push_str(first_page[cursor]);
                acc.push(' ');
                cursor += 1;
            }
        }
    } else {
        let mut title = Vec::new();
        // Skip blank lines and stray symbols (QED boxes out of reading order).
        while cursor < first_page.len() && !first_page[cursor].chars().any(char::is_alphanumeric) {
            cursor += 1;
        }
        while cursor < first_page.len() && !first_page[cursor].trim().is_empty() && title.len() < 3 {
            let l = first_page[cursor].trim();
            if !title.is_empty() && (l.contains(" and ") || l.contains(',') || l.contains('@')) {
                break;
            }
            title.push(l.to_string());
            cursor += 1;
            if l.ends_with('.') {
                break;
            }
        }
        s.title = title.join(" ");
    }
    s.authors = author_names(first_page.get(cursor..).unwrap_or_default());

    // ------------------------------------------------------------------ body
    /// What is being read; statements and proofs with their element.
    #[derive(Clone, Copy, PartialEq)]
    enum State {
        Prose,
        Statement(usize),
        Proof(usize),
        Abstract,
        Bibliography,
    }
    let mut state = State::Prose;
    let mut cur_section: Option<String> = None;
    let mut statement_lines = 0usize;
    let mut proof_lines = 0usize;
    let mut last_provable: Option<usize> = None;
    let mut ids: HashMap<String, usize> = HashMap::new();
    let mut abstract_buf: Vec<String> = Vec::new();
    let mut bib_cur: Option<BibEntry> = None;
    let mut in_appendix = false;
    // The previous non-blank line, and whether a structural boundary (blank
    // line, header, end of proof) separates it from the current one.
    let mut prev_text = String::new();
    let mut prev_boundary = true;
    // Gaps passed since the text of a statement or an abstract last went on.
    let mut gap = false;
    // Whether the type says that the text before is over.
    let mut over = false;
    // What a figure or a table interrupts.
    let mut interrupted: Option<State> = None;
    let mut numerals = Numerals::default();
    // Lines before this one have been dealt with.
    let mut next = 0;

    for (idx, (page, line)) in lines.iter().enumerate() {
        if idx < next {
            continue;
        }
        over |= line.contains(END);
        let whole = whole_heading(&lines, idx).map(|(t, more)| {
            next = idx + more + 1;
            t
        });
        let line = EQUATION.replace(whole.as_deref().unwrap_or(line), "").replace(APART, " ");
        let t = line.trim();
        if CONTENTS.is_match(t) {
            next = contents_end(&lines, idx);
            if state == State::Abstract {
                state = State::Prose;
            }
            prev_boundary = true;
            continue;
        }
        let blank = t.is_empty();
        let after_gap = prev_boundary;
        let dangling = expects_more(&prev_text);
        let continues_sentence =
            !prev_boundary && !prev_text.ends_with(['.', '!', '?', ':', '□', '■', '∎', ')']) && !prev_text.is_empty();
        if blank {
            prev_boundary = true;
        } else {
            prev_boundary = is_qed_line(t);
            prev_text = t.to_string();
        }

        // Section headers end everything except the bibliography.
        if !blank && state != State::Bibliography {
            let mut header: Option<(String, String)> = None;
            if UNNUMBERED.is_match(t) {
                header = Some((String::new(), t.trim_end_matches('.').to_string()));
            } else if let Some(h) = numerals.next(t) {
                header = Some(h);
            } else if let Some(c) = SECTION.captures(t) {
                let num = c["num"].to_string();
                let title = c["title"].trim().to_string();
                let letter = num.chars().next().is_some_and(|c| c.is_ascii_uppercase());
                let prev_blank = idx == 0 || lines[idx - 1].1.trim().is_empty() || lines[idx - 1].0 != *page;
                if looks_like_section(&num, &title) && (!letter || in_appendix) && (prev_blank || t.len() < 50) {
                    header = Some((num, title));
                }
            }
            if let Some((num, title)) = header {
                let is = |w: &str| title.get(..w.len()).is_some_and(|x| x.eq_ignore_ascii_case(w));
                in_appendix |= is("Appendix") || is("References") || is("Bibliography");
                let works = title.eq_ignore_ascii_case("References") || title.eq_ignore_ascii_case("Bibliography");
                state = if works { State::Bibliography } else { State::Prose };
                let label = if num.is_empty() { title.clone() } else { format!("{num} {title}") };
                cur_section = Some(label);
                let level = num.matches('.').count() as u8 + 1;
                s.sections.push(Section { number: num, title, page: *page, level, order: idx, anchor: None });
                prev_boundary = true;
                continue;
            }
        }

        // Behind the caption of a figure, the text that it interrupts goes on.
        if let (State::Statement(i), Some(before)) = (state, interrupted)
            && gap
            && !blank
            && floats(s.elements[i].kind)
        {
            state = before;
            interrupted = None;
            gap = matches!(before, State::Statement(_));
        }

        match state {
            State::Bibliography => {
                if blank {
                    continue;
                }
                if let Some(c) = BIB_ENTRY.captures(t) {
                    if let Some(b) = bib_cur.take() {
                        s.bibliography.push(b);
                    }
                    let key =
                        c.name("key").or_else(|| c.name("num")).map(|m| m.as_str().to_string()).unwrap_or_default();
                    bib_cur = Some(BibEntry { key, text: c["rest"].to_string() });
                } else if let Some(b) = bib_cur.as_mut() {
                    b.text.push(' ');
                    b.text.push_str(t);
                }
                continue;
            }
            State::Abstract => {
                if blank {
                    gap = !abstract_buf.is_empty();
                    continue;
                }
                let ends = KEYWORDS_LINE.is_match(t);
                if !ends
                    && (!std::mem::take(&mut gap)
                        || (!std::mem::take(&mut over) && goes_on(abstract_buf.last().map_or("", String::as_str), t)))
                {
                    abstract_buf.push(t.to_string());
                    continue;
                }
                state = State::Prose;
            }
            _ => {}
        }

        if s.abstract_text.is_empty()
            && abstract_buf.is_empty()
            && let Some(rest) = t.strip_prefix("Abstract").or_else(|| t.strip_prefix("ABSTRACT"))
        {
            let rest = rest.trim_start_matches(['.', ':', '—', '-', ' ']);
            if !rest.is_empty() {
                abstract_buf.push(rest.to_string());
            }
            state = State::Abstract;
            (gap, over) = (false, false);
            continue;
        }
        if !abstract_buf.is_empty() && s.abstract_text.is_empty() && state != State::Abstract {
            s.abstract_text = abstract_buf.join(" ");
        }

        // Some styles put nothing between a heading and the statement.
        if let Some(c) = ENV.captures(t).or_else(|| BARE_ENV.captures(t).filter(|_| after_gap)) {
            let kind = ElementKind::from_word(&c["kind"]);
            let sep_ok = !c["sep"].is_empty() || c["rest"].is_empty() || after_gap;
            // "... the proof of\nTheorem 1." ends a sentence; it is not a header.
            // A QED mark on the same line ("Theorem 1. □") ends the proof too.
            let rest_lower = c["rest"].chars().next().is_none_or(|ch| ch.is_lowercase()) || is_qed_line(&c["rest"]);
            let mid_sentence = continues_sentence && c.name("title").is_none() && (rest_lower || dangling);
            // "Corollary 2.3 (rounding) gives ..." names no "Corollary 2".
            let cut = c.name("sep").is_some_and(|m| t[m.end()..].starts_with(|c: char| c.is_ascii_digit()));
            if let (Some(kind), true, false) = (kind, sep_ok, mid_sentence || cut) {
                let number = c["num"].to_string();
                let title = c.name("title").map(|m| m.as_str().trim().to_string());
                let mut id = format!("{}-{}", kind.as_str(), number.to_lowercase());
                if let Some(&prev) = ids.get(&id) {
                    let informal =
                        s.elements[prev].title.as_ref().is_some_and(|t| t.to_lowercase().contains("informal"));
                    if informal {
                        s.elements[prev].id = format!("{id}-informal");
                    } else {
                        id = format!("{id}-{}", s.elements.len());
                    }
                }
                ids.insert(id.clone(), s.elements.len());
                if kind.is_provable() {
                    last_provable = Some(s.elements.len());
                }
                s.elements.push(Element {
                    id,
                    kind,
                    number,
                    title,
                    page: *page,
                    order: idx,
                    section: cur_section.clone(),
                    statement: c["rest"].trim().to_string(),
                    proof: None,
                    refs: Vec::new(),
                    section_refs: Vec::new(),
                    citations: Vec::new(),
                    anchor: None,
                    label: None,
                });
                interrupted = match state {
                    _ if !floats(kind) => None,
                    State::Statement(i) if floats(s.elements[i].kind) => interrupted,
                    State::Statement(_) | State::Proof(_) => Some(state),
                    _ => None,
                };
                state = State::Statement(s.elements.len() - 1);
                statement_lines = 1;
                (gap, over) = (false, false);
                continue;
            }
        }

        if let Some(c) = PROOF.captures(t) {
            let sketch = c["kw"].to_lowercase().contains("sketch") || c["kw"].to_lowercase().contains("idea");
            let target = c.name("target").and_then(|m| {
                let mut parts = m.as_str().split_whitespace();
                let kind = ElementKind::from_word(parts.next()?)?;
                let num = parts.next()?;
                Some(format!("{}-{}", kind.as_str(), num.to_lowercase()))
            });
            let owner = target
                .and_then(|id| ids.get(&id).copied())
                .or(last_provable)
                .filter(|&i| s.elements[i].proof.is_none());
            if let Some(i) = owner {
                s.elements[i].proof = Some(ProofBlock {
                    page: *page,
                    end_page: *page,
                    text: c["rest"].trim().to_string(),
                    qed: is_qed_line(t),
                    sketch,
                    anchor: None,
                });
                state = if is_qed_line(t) { State::Prose } else { State::Proof(i) };
                interrupted = None;
                proof_lines = 1;
                last_provable = None;
                continue;
            }
        }

        match state {
            State::Statement(i) => {
                let el = &mut s.elements[i];
                if blank {
                    gap = !el.statement.is_empty();
                    continue;
                }
                if std::mem::take(&mut gap)
                    && (floats(el.kind) || std::mem::take(&mut over) || !goes_on(&el.statement, t))
                {
                    state = State::Prose;
                    continue;
                }
                if !el.statement.is_empty() {
                    el.statement.push(' ');
                }
                el.statement.push_str(t);
                statement_lines += 1;
                if statement_lines > 40 {
                    state = State::Prose;
                }
            }
            State::Proof(i) => {
                let p = s.elements[i].proof.as_mut().expect("the state is set with the proof");
                if !blank {
                    if !p.text.is_empty() {
                        p.text.push(' ');
                    }
                    p.text.push_str(t);
                    p.end_page = *page;
                    proof_lines += 1;
                }
                // A proof without a visible end is closed after 400 lines.
                if is_qed_line(t) || proof_lines > 400 {
                    p.qed = true;
                    state = State::Prose;
                }
            }
            _ => {}
        }
    }
    if let Some(b) = bib_cur.take() {
        s.bibliography.push(b);
    }
    if s.abstract_text.is_empty() && !abstract_buf.is_empty() {
        s.abstract_text = abstract_buf.join(" ");
    }

    // ------------------------------------------------------ references
    let known: BTreeSet<String> = s.elements.iter().map(|e| e.id.clone()).collect();
    for e in &mut s.elements {
        let mut text = e.statement.clone();
        if let Some(p) = &e.proof {
            text.push(' ');
            text.push_str(&p.text);
        }
        let (refs, secs) = cross_refs(&text);
        e.refs = refs.into_iter().filter(|r| r != &e.id && known.contains(r)).collect();
        e.section_refs = secs;
        e.citations = citations(&text);
    }
    s
}

/// Element ids and section numbers referenced in `text`.
pub fn cross_refs(text: &str) -> (Vec<String>, Vec<String>) {
    let mut refs = Vec::new();
    let mut secs = Vec::new();
    for c in XREF.captures_iter(text) {
        if let Some(parts) = c.name("parts") {
            secs.extend(NUM.find_iter(parts.as_str()).map(|m| m.as_str().to_string()));
            continue;
        }
        let word = &c["kind"];
        let nums: Vec<&str> = NUM.find_iter(&c["nums"]).map(|m| m.as_str()).collect();
        let Some(kind) = ElementKind::from_word(word) else { continue };
        let mut expanded: Vec<String> = nums.iter().map(|n| n.to_string()).collect();
        // "Lemmas 3-5": expand simple integer ranges.
        if nums.len() == 2
            && (c["nums"].contains('–') || c["nums"].contains('-') || c["nums"].contains(" to "))
            && let (Ok(a), Ok(b)) = (nums[0].parse::<u32>(), nums[1].parse::<u32>())
            && a < b
            && b - a < 20
        {
            expanded = (a..=b).map(|x| x.to_string()).collect();
        }
        for n in expanded {
            let id = format!("{}-{}", kind.as_str(), n.to_lowercase());
            if !refs.contains(&id) {
                refs.push(id);
            }
        }
    }
    (refs, secs)
}

/// Citation keys such as `[GMW91]`, `[BCS16, Thm. 3]` or `[12]`.
pub fn citations(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for c in CITE.captures_iter(text) {
        for part in c[1].split([',', ';']) {
            let k = part.trim();
            if CITE_KEY.is_match(k) && !out.iter().any(|x: &String| x == k) {
                out.push(k.to_string());
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE1: &str = "A Note on Things\nAlice Smith and Bob Jones\nSome University\n\nAbstract. We study things.\nThey are interesting.\n\n1 Introduction\nWe build on [GMW91, Nao91] and Lemma 2.\n2 Preliminaries\nDefinition 1 (One-Way Function). A function is one-way if\nit is hard to invert.\nLemma 2. If OWFs exist then PRGs exist.\n\nProof. By [HILL99] and Definition 1.\n□\nTheorem 3 (Main). Assuming PRGs, commitments exist.\nProof sketch. Combine Lemma 2 and Lemmas 4-5. ⊓⊔\n";
    const PAGE2: &str = "Lemma 4. Something.\nLemma 5. Something else.\nReferences\n[GMW91] O. Goldreich, S. Micali, A. Wigderson. Proofs.\nJACM 1991.\n[Nao91] M. Naor. Bit commitment.\n";

    #[test]
    fn segments_a_small_paper() {
        let s = segment(&[PAGE1.to_string(), PAGE2.to_string()], None);
        assert_eq!(s.title, "A Note on Things");
        assert_eq!(s.authors, vec!["Alice Smith", "Bob Jones"]);
        assert_eq!(s.abstract_text, "We study things. They are interesting.");
        let ids: Vec<&str> = s.elements.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, vec!["definition-1", "lemma-2", "theorem-3", "lemma-4", "lemma-5"]);
        let d1 = &s.elements[0];
        assert_eq!(d1.title.as_deref(), Some("One-Way Function"));
        assert_eq!(d1.statement, "A function is one-way if it is hard to invert.");
        let l2 = &s.elements[1];
        assert!(l2.proof.as_ref().unwrap().qed);
        assert_eq!(l2.refs, vec!["definition-1"]);
        assert_eq!(l2.citations, vec!["HILL99"]);
        let t3 = &s.elements[2];
        assert!(t3.proof.as_ref().unwrap().sketch);
        assert_eq!(t3.refs, vec!["lemma-2", "lemma-4", "lemma-5"]);
        assert_eq!(s.bibliography.len(), 2);
        assert_eq!(s.bibliography[0].key, "GMW91");
        assert!(s.bibliography[0].text.contains("JACM 1991."));
        assert!(s.sections.iter().any(|x| x.title == "Preliminaries"));
    }

    #[test]
    fn authors_in_every_common_layout() {
        let read = |front: &str| {
            let page =
                format!("A Note on Things\n\n{front}\n\nAbstract. We study things.\n\n1 Introduction\nWe begin.\n");
            segment(&[page], None).authors
        };
        let three = ["Alice Smith", "Bob Q. Jones", "Carol van der Berg"];
        // In one line, with marks that lead to the places below.
        assert_eq!(
            read(
                "Alice Smith^1, Bob Q. Jones^2, and Carol van der Berg^{1,2}\n\n^1 ETH Zurich\nalice@ethz.ch\n^2 Big Lab"
            ),
            three
        );
        assert_eq!(read("Alice Smith1,2 and Bob Q. Jones∗\n\n1 ETH Zurich\n2 Some Place"), three[..2]);
        // One per line.
        assert_eq!(read("Alice Smith\nBob Q. Jones\nCarol van der Berg\nUniversity of Somewhere"), three);
        // Blocks side by side, the place under the name.
        assert_eq!(
            read(
                "Alice Smith∗\nUniversity of Somewhere\n\nBob Q. Jones\nTel Aviv\n\nCarol van der Berg\nETH Zurich\n\nDecember 24, 2026"
            ),
            three
        );
        // The name in larger type, and so in a block of its own.
        assert_eq!(
            read(
                "Alice Smith\n\nalice@some.edu\nIndependent Researcher†\n\nBob Q. Jones\n\nbob@lab.com\nBig Bell Europe\n\nCarol van der Berg\n\ncarol@ethz.ch\nETH Zurich"
            ),
            three
        );
        assert_eq!(read("Full Version\n\nAlice Smith\tBob Q. Jones\nMIT\tETH Zurich"), three[..2]);
        assert!(read("We show that things are interesting.").is_empty());
    }

    #[test]
    fn a_table_of_contents_is_no_text() {
        let page = "A Note on Things\nAlice Smith\n\nContents\n\n1 Introduction\n\n2 Lower bounds for\nnon-interactive proofs . . . . . 7\n2.1 The outer game . . . . 12\nReferences\n\n1 Introduction\nWe begin.\n\n2 Lower bounds for non-interactive proofs\nTheorem 2.1. Something holds.\n\n2.1 The outer game\nMore text.\n\nReferences\n[1] A. Smith. A work.\n";
        let s = segment(&[page.to_string()], None);
        let titles: Vec<&str> = s.sections.iter().map(|x| x.title.as_str()).collect();
        assert_eq!(titles, ["Introduction", "Lower bounds for non-interactive proofs", "The outer game", "References"]);
        assert_eq!((s.elements.len(), s.bibliography.len()), (1, 1));
    }

    #[test]
    fn numerals_and_capitals() {
        let page = "On Things\n\nAbstract\u{2014}We study things.\n\nI. INTRODUCTION\nWe begin.\n\nA. The statement\nTheorem I.1 (Main). Something holds.\nPROOF. By Section II-A. \u{2294}\u{2293}\n\nII. TOOLS\nD. Boneh and others found them.\nA. A lemma\nLEMMA II.1. Something else holds.\n\nREFERENCES\n[1] A. Smith. A work.\n";
        let s = segment(&[page.to_string()], Some("On Things in General"));
        assert_eq!(s.abstract_text, "We study things.");
        let numbers: Vec<&str> = s.sections.iter().map(|x| x.number.as_str()).collect();
        assert_eq!(numbers, ["I", "I-A", "II", "II-A", ""]);
        let ids: Vec<&str> = s.elements.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["theorem-i.1", "lemma-ii.1"]);
        assert!(s.elements[0].proof.as_ref().unwrap().qed);
        assert_eq!(s.elements[0].section_refs, ["II-A"]);
        assert_eq!(s.bibliography.len(), 1);
    }

    #[test]
    fn headings_over_two_lines_or_without_a_stop() {
        let page = "Theorem A.1 (Unique games; Theorem 1.1 of\n[KM02] (informal)). It is hard.\n\nLemma 2 For every x there is a y with\nx < y\t(3)\nand more.\n\nWe use Lemma 2, Theorem 1 and\nTheorem A.1. The last of these is deep.\n";
        let s = segment(&[page.to_string()], None);
        let ids: Vec<&str> = s.elements.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["theorem-a.1", "lemma-2"]);
        assert_eq!(s.elements[0].title.as_deref(), Some("Unique games; Theorem 1.1 of [KM02] (informal)"));
        assert_eq!(s.elements[0].statement, "It is hard.");
        assert_eq!(s.elements[1].statement, "For every x there is a y with x < y and more.");
    }

    #[test]
    fn hyphens_at_the_end_of_a_line() {
        let page = "Theorem 1. A one-\nway function, an algo-\nrithm and an n-\nbit string. Both one-way functions and algorithms are used.\n";
        let s = segment(&[page.to_string()], None);
        assert!(s.elements[0].statement.starts_with("A one-way function, an algorithm and an n-bit string."));
    }

    #[test]
    fn prose_mentions_are_not_environments() {
        let s = segment(
            &["Theorem 3 shows that the scheme is secure.\nLemma 4 and Lemma 5 are standard.\n".to_string()],
            None,
        );
        assert!(s.elements.is_empty());
        let s = segment(
            &["Theorem 1. Something holds.\n\nProof. We conclude, which completes the proof of\nTheorem 1.\n□\n"
                .to_string()],
            None,
        );
        assert_eq!(s.elements.len(), 1);
        assert!(s.elements[0].proof.as_ref().unwrap().qed);
    }
}
