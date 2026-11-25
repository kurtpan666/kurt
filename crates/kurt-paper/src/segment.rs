//! Structural decomposition of a paper's text: title, authors, abstract,
//! sections, numbered environments (definitions, theorems, lemmas, ...),
//! proofs, cross-references, citations and the bibliography.

use std::collections::{BTreeSet, HashMap};
use std::sync::LazyLock;

use regex::Regex;
use serde::Serialize;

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

static ENV: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^(?P<kind>Definition|Theorem|Lemma|Corollary|Proposition|Claim|Assumption|Conjecture|Construction|Protocol|Algorithm|Remark|Example|Fact|Observation|Notation|Problem|Game|Experiment|Hybrid|Figure|Fig\.|Table)\s+(?P<num>[A-Z]?\d+(?:\.\d+)*[a-z]?)\s*(?:\((?P<title>[^()]{1,120})\))?\s*(?P<sep>[.:]|$)\s*(?P<rest>.*)$",
    )
    .expect("valid regex")
});

static PROOF: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^(?P<kw>Proof(?:\s+[Ss]\s?k\s?e\s?t\s?c\s?h|\s+[Ii]dea|\s+[Oo]verview)?)(?:\s+(?:of|for)\s+(?P<target>(?:Theorem|Lemma|Claim|Corollary|Proposition)\s+[A-Z]?\d+(?:\.\d+)*))?\s*[.:]\s*(?P<rest>.*)$",
    )
    .expect("valid regex")
});

static SECTION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?P<num>\d{1,2}(?:\.\d{1,2}){0,3}|[A-H](?:\.\d{1,2}){0,3})\.?\s+(?P<title>[A-Z][^=≤≥<>]{1,78})$")
        .expect("valid regex")
});

static UNNUMBERED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:Introduction|Preliminaries|Conclusions?|Discussion|Acknowledge?ments?|References|Bibliography|Appendix(?:\s+[A-H])?|Related [Ww]ork|Our [Cc]ontributions?|Technical [Oo]verview)\.?$")
        .expect("valid regex")
});

static XREF: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\b(?P<kind>Theorems?|Thms?\.|Lemmas?|Lems?\.|Definitions?|Defs?\.|Corollar(?:y|ies)|Cors?\.|Propositions?|Props?\.|Claims?|Assumptions?|Constructions?|Protocols?|Algorithms?|Figures?|Figs?\.|Sections?|Secs?\.|Appendix|Appendices|Games?|Hybrids?)\s*~?\s*(?P<nums>[A-Z]?\d+(?:\.\d+)*[a-z]?(?:\s*(?:,|and|&|–|-|to|or)\s*[A-Z]?\d+(?:\.\d+)*[a-z]?)*)",
    )
    .expect("valid regex")
});

static NUM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Z]?\d+(?:\.\d+)*[a-z]?").expect("valid regex"));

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
    let l = SPACES.replace_all(l.trim_end(), " ");
    SPLIT_KEYWORD.replace_all(&l, |c: &regex::Captures<'_>| c[0].replacen(' ', "", 1)).into_owned()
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
    let repeated = |l: &str| norm.len() >= 3 && counts.get(l.trim()).copied().unwrap_or(0) * 2 >= norm.len();

    let mut out: Vec<(usize, String)> = Vec::new();
    for (pi, page) in norm.iter().enumerate() {
        for l in page {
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
                prev.pop();
                prev.push_str(t);
                continue;
            }
            out.push((pi + 1, t.to_string()));
        }
    }
    out
}

fn looks_like_section(num: &str, title: &str) -> bool {
    let words = title.split_whitespace().count();
    words <= 12
        && !title.ends_with('.')
        && !title.ends_with(',')
        && title.len() <= 80
        && !title.contains("  ")
        && !(num.chars().all(|c| c.is_ascii_digit()) && num.len() > 2)
}

pub fn segment(pages: &[String], meta_title: Option<&str>) -> Structure {
    let lines = preprocess(pages);
    let mut s = Structure { pages: pages.iter().map(|p| kurt_kb::normalize(p)).collect(), ..Structure::default() };
    s.words = lines.iter().map(|(_, l)| l.split_whitespace().count()).sum();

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
    let candidates = first_page.iter().skip(cursor).map(|l| l.trim()).filter(|l| !l.is_empty()).take(6);
    // Names may come one per line (authors set side by side); the first
    // line that is not a name after some names ends the list.
    for t in candidates {
        if t.starts_with("Abstract") {
            break;
        }
        let lower = t.to_lowercase();
        let affiliation = t.contains('@')
            || ["university", "institute", "universität", "université", "college", "laboratory", "labs", "inc."]
                .iter()
                .any(|k| lower.contains(k));
        let name_like = !affiliation
            && t.split_whitespace()
                .all(|w| w.chars().next().is_some_and(|c| c.is_uppercase()) || w == "and" || w.len() <= 3);
        if !name_like {
            if s.authors.is_empty() {
                continue;
            }
            break;
        }
        for a in t.split([',', ';']).flat_map(|x| x.split(" and ")) {
            // Affiliation marks: digits, stars, daggers, and `^{1}` from word boxes.
            let a = a.split('^').next().unwrap_or("");
            let a = a.trim().trim_matches(|c: char| c.is_ascii_digit() || c == '*' || c == '†' || c == '∗');
            if a.split_whitespace().count() >= 2 && a.len() < 60 {
                s.authors.push(a.to_string());
            }
        }
    }

    // ------------------------------------------------------------------ body
    #[derive(PartialEq)]
    enum State {
        Prose,
        Statement,
        Proof,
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

    for (idx, (page, line)) in lines.iter().enumerate() {
        let t = line.trim();
        let blank = t.is_empty();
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
                if title.starts_with("Appendix") || title.starts_with("References") || title.starts_with("Bibliography")
                {
                    in_appendix = true;
                }
                if title == "References" || title == "Bibliography" {
                    state = State::Bibliography;
                } else {
                    state = State::Prose;
                }
                let label = if num.is_empty() { title.clone() } else { format!("{num} {title}") };
                cur_section = Some(label);
                let level = num.matches('.').count() as u8 + 1;
                s.sections.push(Section { number: num, title, page: *page, level, anchor: None });
                prev_boundary = true;
                continue;
            }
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
                if blank && !abstract_buf.is_empty() {
                    state = State::Prose;
                } else if !blank {
                    abstract_buf.push(t.to_string());
                }
                continue;
            }
            _ => {}
        }

        if s.abstract_text.is_empty() && abstract_buf.is_empty() && t.starts_with("Abstract") {
            let rest = t.trim_start_matches("Abstract").trim_start_matches(['.', ':', '—', '-', ' ']);
            if !rest.is_empty() {
                abstract_buf.push(rest.to_string());
            }
            state = State::Abstract;
            continue;
        }
        if !abstract_buf.is_empty() && s.abstract_text.is_empty() && state != State::Abstract {
            s.abstract_text = abstract_buf.join(" ");
        }

        if let Some(c) = ENV.captures(t) {
            let kind = ElementKind::from_word(&c["kind"]);
            let sep_ok = !c["sep"].is_empty() || c["rest"].is_empty();
            // "... the proof of\nTheorem 1." ends a sentence; it is not a header.
            // A QED mark on the same line ("Theorem 1. □") ends the proof too.
            let rest_lower = c["rest"].chars().next().is_none_or(|ch| ch.is_lowercase()) || is_qed_line(&c["rest"]);
            let mid_sentence = continues_sentence && c.name("title").is_none() && rest_lower;
            if let (Some(kind), true, false) = (kind, sep_ok, mid_sentence) {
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
                    section: cur_section.clone(),
                    statement: c["rest"].trim().to_string(),
                    proof: None,
                    refs: Vec::new(),
                    section_refs: Vec::new(),
                    citations: Vec::new(),
                    anchor: None,
                    label: None,
                });
                state = State::Statement;
                statement_lines = 1;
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
                state = if is_qed_line(t) { State::Prose } else { State::Proof };
                proof_lines = 1;
                last_provable = None;
                continue;
            }
        }

        match state {
            State::Statement => {
                let el = s.elements.last_mut().expect("statement state implies an element");
                if blank {
                    if !el.statement.is_empty() {
                        state = State::Prose;
                    }
                } else {
                    if !el.statement.is_empty() {
                        el.statement.push(' ');
                    }
                    el.statement.push_str(t);
                    statement_lines += 1;
                    if statement_lines > 40 {
                        state = State::Prose;
                    }
                }
            }
            State::Proof => {
                let el = s
                    .elements
                    .iter_mut()
                    .rev()
                    .find(|e| e.proof.as_ref().is_some_and(|p| !p.qed))
                    .expect("proof state implies an open proof");
                let p = el.proof.as_mut().expect("open proof");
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
        let word = &c["kind"];
        let nums: Vec<&str> = NUM.find_iter(&c["nums"]).map(|m| m.as_str()).collect();
        let lower = word.to_lowercase();
        if lower.starts_with("sec") || lower.starts_with("append") {
            secs.extend(nums.iter().map(|n| n.to_string()));
            continue;
        }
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
