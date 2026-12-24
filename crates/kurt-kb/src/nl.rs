//! A small, transparent natural-language front end.
//!
//! Questions are mapped to Kurt Logic queries and hypotheses by patterns over
//! recognised concepts; the resulting query is always shown to the user, so
//! the translation can be checked and corrected. Nothing here is trusted:
//! answers still come from the engine and are certified by the kernel.

use kurt_kernel::Term;
use serde::Serialize;

use crate::{Kind, KnowledgeBase, Mention, normalize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "intent", rename_all = "snake_case")]
pub enum Intent {
    /// Does X yield Y?
    Implies {
        from: String,
        to: String,
    },
    /// Do X and Y together yield Z?
    Joint {
        from: Vec<String>,
        to: String,
    },
    /// What follows from X?
    Consequences {
        of: String,
    },
    /// What yields X?
    Constructions {
        of: String,
    },
    /// Under the hypotheses, does X exist / hold?
    Holds {
        of: String,
    },
    /// Is A ⊆ B?
    Subset {
        a: String,
        b: String,
    },
    /// What is X?
    Explain {
        of: String,
    },
    /// Which of Impagliazzo's worlds remain?
    Worlds,
    /// Is X broken by quantum computers?
    Quantum {
        of: String,
    },
    /// Which barriers constrain X?
    Barriers {
        of: String,
    },
    /// What follows from the hypotheses alone?
    WhatIf,
    /// The question was already a Kurt Logic query.
    Query,
    Unknown,
}

#[derive(Clone, Debug, Serialize)]
pub struct Interpretation {
    pub intent: Intent,
    /// The Kurt Logic query to run, if any.
    pub query: Option<String>,
    pub hypotheses: Vec<String>,
    pub concepts: Vec<String>,
    /// How the question was read, in words.
    pub reading: String,
}

pub fn interpret(kb: &KnowledgeBase, question: &str) -> Interpretation {
    let q = normalize(question.trim());
    if looks_like_query(&q) && kurt_logic::parse_query(&q).is_ok() {
        return Interpretation {
            intent: Intent::Query,
            query: Some(q.trim_start_matches("?-").trim().to_string()),
            hypotheses: Vec::new(),
            concepts: Vec::new(),
            reading: "Kurt Logic query".into(),
        };
    }

    // Split off hypothesis clauses ("if ...", "assume ...", "suppose ...").
    let (hyp_text, main_text) = split_hypotheses(&q);
    let mut hypotheses = Vec::new();
    for clause in &hyp_text {
        hypotheses.extend(parse_statements(kb, clause));
    }
    let main_lower = main_text.to_lowercase();
    let mut concepts = mentions(kb, &main_text);
    // Class relations in the main clause ("Is BPP in PH?").
    let relations = class_relations(kb, &main_text);

    let first = concepts.first().cloned();
    let second = concepts.get(1).cloned();
    let has = |words: &[&str]| words.iter().any(|w| main_lower.contains(w));

    let (intent, query) = if has(&["world", "impagliazzo"]) {
        (Intent::Worlds, Some("excluded(W)".to_string()))
    } else if let Some(rel) = relations.first().filter(|_| !has(&["collapse"])) {
        match rel {
            Relation::Subset(a, b) => {
                (Intent::Subset { a: a.clone(), b: b.clone() }, Some(format!("subset({a}, {b})")))
            }
            Relation::NotSubset(a, b) => {
                (Intent::Subset { a: a.clone(), b: b.clone() }, Some(format!("not_subset({a}, {b})")))
            }
        }
    } else if has(&["quantum"]) && first.is_some() {
        let x = first.clone().unwrap_or_default();
        let is_construction = kb.concept(&x).is_some_and(|c| matches!(c.kind, Kind::Construction | Kind::Protocol));
        let q = if is_construction { format!("quantum_vulnerable({x})") } else { format!("broken_by_quantum({x})") };
        (Intent::Quantum { of: x }, Some(q))
    } else if has(&["barrier", "obstacle", "why is it hard", "why hard"]) && first.is_some() {
        let x = first.clone().unwrap_or_default();
        (Intent::Barriers { of: x.clone() }, Some(format!("barrier(B, {x})")))
    } else if let Some((from, to)) = joint_sources(kb, &concepts, &main_lower)
        && has(&[
            " imply",
            " implies",
            "yield",
            " give",
            " get",
            " from ",
            "build",
            "construct",
            "obtain",
            "→",
            "=>",
            "->",
            "⇒",
        ])
    {
        for f in &from {
            let h = format!("holds({f})");
            if !hypotheses.contains(&h) {
                hypotheses.push(h);
            }
        }
        let q = format!("holds({to})");
        (Intent::Joint { from, to }, Some(q))
    } else if let (Some(a), Some(b)) = (&first, &second)
        && (has(&[" imply", " implies", "yield", " give", " from ", "build", "construct", "→", "=>", "->", "⇒"]))
        && !has(&["what does", "what can", "consequence"])
    {
        let (from, to) = if has(&[" from "]) && has(&["build", "construct", "get", "obtain"]) {
            (b.clone(), a.clone())
        } else {
            (a.clone(), b.clone())
        };
        (Intent::Implies { from: from.clone(), to: to.clone() }, Some(format!("implies({from}, {to})")))
    } else if let Some(x) = &first
        && has(&[
            "what does",
            "what can we build from",
            "what can i build from",
            "consequence",
            "what follows from",
            "what do we get from",
            "what does it give",
        ])
    {
        (Intent::Consequences { of: x.clone() }, Some(format!("implies({x}, Y)")))
    } else if let Some(x) = &first
        && !hypotheses.is_empty()
        && has(&["exist", "can we", "possible", "hold", "secure", "build", "construct"])
    {
        (Intent::Holds { of: x.clone() }, Some(format!("holds({x})")))
    } else if let Some(x) = &first
        && has(&[
            "how",
            "construct",
            "build",
            "from what",
            "constructions of",
            "based on",
            "what implies",
            "what gives",
            "obtain",
        ])
    {
        (Intent::Constructions { of: x.clone() }, Some(format!("implies(Y, {x})")))
    } else if let Some(x) = &first
        && concepts.len() == 1
    {
        (Intent::Explain { of: x.clone() }, Some(format!("kind({x}, K)")))
    } else if let (Some(a), Some(b)) = (&first, &second) {
        (Intent::Implies { from: a.clone(), to: b.clone() }, Some(format!("implies({a}, {b})")))
    } else if !hypotheses.is_empty() {
        (Intent::WhatIf, Some("subset(ph, X)".to_string()))
    } else {
        (Intent::Unknown, None)
    };

    concepts.dedup();
    let reading = describe(kb, &intent, &hypotheses);
    Interpretation { intent, query, hypotheses, concepts, reading }
}

/// "A plus B gives C", "C from A and B": several sources joined by a
/// conjunction and one target. Returns (sources, target).
fn joint_sources(kb: &KnowledgeBase, concepts: &[String], lower: &str) -> Option<(Vec<String>, String)> {
    if concepts.len() < 3 {
        return None;
    }
    let joined =
        [" plus ", " and ", " together with ", " combined with ", " + ", " with "].iter().any(|w| lower.contains(w));
    if !joined {
        return None;
    }
    let usable =
        |c: &String| kb.concept(c).is_some_and(|k| matches!(k.kind, Kind::Primitive | Kind::Assumption | Kind::Model));
    let target_first =
        lower.contains(" from ") && ["build", "construct", "get", "obtain"].iter().any(|w| lower.contains(w));
    let (target, sources): (String, Vec<String>) = if target_first {
        (concepts[0].clone(), concepts[1..].to_vec())
    } else {
        (concepts[concepts.len() - 1].clone(), concepts[..concepts.len() - 1].to_vec())
    };
    let sources: Vec<String> = sources.into_iter().filter(|c| usable(c) && *c != target).collect();
    (sources.len() >= 2 && kb.concept(&target).is_some()).then_some((sources, target))
}

fn looks_like_query(q: &str) -> bool {
    let t = q.trim_start_matches("?-").trim();
    t.contains('(') && t.ends_with([')', '.']) && t.chars().next().is_some_and(|c| c.is_ascii_lowercase())
}

fn split_hypotheses(q: &str) -> (Vec<String>, String) {
    const OPENERS: [&str; 8] =
        ["if ", "assume ", "assuming ", "suppose ", "supposing ", "given that ", "given ", "under "];
    let mut hyps = Vec::new();
    let mut main = Vec::new();
    for part in q.split([',', ';', '?']) {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        let lower = p.to_lowercase();
        let mut rest = None;
        for o in OPENERS {
            if let Some(i) = lower.find(o)
                && (i == 0 || lower[..i].ends_with(' '))
            {
                // Everything after the opener is a hypothesis; "then" ends it.
                let tail = &p[i + o.len()..];
                let (h, m) = match tail.to_lowercase().find(" then ") {
                    Some(j) => (tail[..j].to_string(), tail[j + 6..].to_string()),
                    None => (tail.to_string(), String::new()),
                };
                if i > 0 {
                    main.push(p[..i].to_string());
                }
                hyps.push(h);
                rest = Some(m);
                break;
            }
        }
        match rest {
            Some(m) if !m.trim().is_empty() => main.push(m),
            Some(_) => {}
            None => main.push(p.to_string()),
        }
    }
    (hyps, main.join(", "))
}

/// Reads what someone assumes, one statement or several, separated by commas
/// or semicolons: words such as "P = NP" or "iO and one-way functions
/// exist", and atoms such as `subset(np, p)` as they are. The error is the
/// part that says nothing Kurt knows of.
pub fn read_assumptions(kb: &KnowledgeBase, text: &str) -> Result<Vec<Term>, String> {
    let text = normalize(text);
    let mut parts = vec![String::new()];
    let mut depth = 0i32;
    for c in text.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        if c == ';' || (c == ',' && depth <= 0) {
            parts.push(String::new());
        } else if let Some(p) = parts.last_mut() {
            p.push(c);
        }
    }
    let mut out: Vec<Term> = Vec::new();
    for part in parts.iter().map(|p| p.trim()).filter(|p| !p.is_empty()) {
        let atoms = if looks_like_query(part) { vec![part.to_string()] } else { parse_statements(kb, part) };
        let read = crate::reason::parse_hypotheses(&atoms).ok().filter(|t| !t.is_empty());
        for t in read.ok_or_else(|| part.to_string())? {
            if !out.contains(&t) {
                out.push(t);
            }
        }
    }
    Ok(out)
}

/// Parses statements such as "P = NP", "NP ⊆ BPP", "OWFs exist",
/// "key agreement does not exist", "LWE is hard" into hypotheses. Several
/// statements may be joined by "and" or "but".
fn parse_statements(kb: &KnowledgeBase, clause: &str) -> Vec<String> {
    let mut out: Vec<Term> = Vec::new();
    for rel in class_relations(kb, clause) {
        let (predicate, a, b) = match &rel {
            Relation::Subset(a, b) => ("subset", a, b),
            Relation::NotSubset(a, b) => ("not_subset", a, b),
        };
        out.push(Term::app(predicate, vec![Term::sym(a), Term::sym(b)]));
    }
    if !out.is_empty() {
        // P = NP assumes one inclusion; the other is known.
        if out.iter().any(|t| !kb.holds(t)) {
            out.retain(|t| !kb.holds(t));
        }
        return out.iter().map(Term::pretty).collect();
    }
    let mut out = Vec::new();
    let lower = clause.to_lowercase();
    if lower.contains("quantum") {
        out.push("quantum_adversary".into());
    }
    for piece in split_conjunction(clause) {
        let pl = piece.to_lowercase();
        let negative = [
            "not exist",
            "don't exist",
            "doesn't exist",
            "do not",
            "does not",
            "is easy",
            "are easy",
            "is broken",
            "are broken",
            "fails",
            "no ",
        ]
        .iter()
        .any(|w| pl.contains(w));
        for c in mentions(kb, &piece) {
            if kb.concept(&c).is_some_and(|k| matches!(k.kind, Kind::Primitive | Kind::Assumption | Kind::Model)) {
                let pred = if negative { "fails" } else { "holds" };
                let h = format!("{pred}({c})");
                if !out.contains(&h) {
                    out.push(h);
                }
            }
        }
    }
    out
}

fn split_conjunction(s: &str) -> Vec<String> {
    let mut parts = vec![s.to_string()];
    for sep in [" and ", " but ", " while "] {
        parts = parts
            .iter()
            .flat_map(|p| {
                let lower = p.to_lowercase();
                let mut out = Vec::new();
                let mut last = 0;
                let mut from = 0;
                while let Some(i) = lower[from..].find(sep) {
                    let at = from + i;
                    out.push(p[last..at].to_string());
                    last = at + sep.len();
                    from = last;
                }
                out.push(p[last..].to_string());
                out
            })
            .collect();
    }
    parts
}

fn mentions(kb: &KnowledgeBase, text: &str) -> Vec<String> {
    let found: Vec<Mention> = kb.lexicon().find_normalized(text);
    let mut out: Vec<String> = Vec::new();
    for m in found {
        if !out.contains(&m.concept) {
            out.push(m.concept);
        }
    }
    // Single-letter classes are not in the lexicon.
    for tok in tokens(text) {
        if let Some(id) = single_letter_class(&tok)
            && !out.iter().any(|c| c == id)
        {
            out.push(id.to_string());
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Relation {
    Subset(String, String),
    NotSubset(String, String),
}

fn single_letter_class(tok: &str) -> Option<&'static str> {
    match tok {
        "P" => Some("p"),
        "L" => Some("l"),
        "E" => Some("e_class"),
        "R" => Some("r_class"),
        _ => None,
    }
}

fn class_token(kb: &KnowledgeBase, tok: &str) -> Option<String> {
    if let Some(id) = single_letter_class(tok) {
        return Some(id.to_string());
    }
    for c in kb.concepts().iter().filter(|c| c.kind == Kind::Class) {
        if c.name == tok || c.acronyms.iter().any(|a| a == tok) || c.id == tok.to_lowercase() && tok.len() > 1 {
            return Some(c.id.clone());
        }
    }
    None
}

fn tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let ops = ['⊆', '⊂', '⊊', '⊄', '⊈', '=', '≠'];
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_alphanumeric() || matches!(c, '/' | '#' | '*' | '^' | '_' | '₂' | 'ᵖ' | '⁰' | '¹') {
            cur.push(c);
            continue;
        }
        if !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
        if c == '!' && chars.peek() == Some(&'=') {
            chars.next();
            out.push("≠".into());
        } else if ops.contains(&c) {
            out.push(c.to_string());
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Finds "A op B" with complexity classes A, B.
fn class_relations(kb: &KnowledgeBase, text: &str) -> Vec<Relation> {
    let toks = tokens(text);
    let mut out = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        let Some(a) = class_token(kb, &toks[i]) else {
            i += 1;
            continue;
        };
        // Operator: one to four tokens.
        let mut j = i + 1;
        let mut op = String::new();
        while j < toks.len() && j <= i + 4 && class_token(kb, &toks[j]).is_none() {
            op.push_str(&toks[j].to_lowercase());
            op.push(' ');
            j += 1;
        }
        let Some(b) = toks.get(j).and_then(|t| class_token(kb, t)) else {
            i += 1;
            continue;
        };
        let op = op.trim();
        let rel = match op {
            "=" | "==" | "equals" | "equal to" | "is equal to" | "is" => {
                out.push(Relation::Subset(a.clone(), b.clone()));
                Some(Relation::Subset(b.clone(), a.clone()))
            }
            "⊆" | "⊂" | "⊊" | "in" | "is in" | "subset" | "subset of" | "is a subset of" | "contained in"
            | "is contained in" | "are in" | "lies in" | "inside" => Some(Relation::Subset(a.clone(), b.clone())),
            "⊄" | "⊈" | "not in" | "is not in" | "not contained in" | "is not contained in" => {
                Some(Relation::NotSubset(a.clone(), b.clone()))
            }
            "≠" | "!=" | "differs from" | "is not" => {
                // Pick the direction that is not already known to hold.
                let ab = kb.holds(&Term::app("subset", vec![Term::sym(&a), Term::sym(&b)]));
                if ab {
                    Some(Relation::NotSubset(b.clone(), a.clone()))
                } else {
                    Some(Relation::NotSubset(a.clone(), b.clone()))
                }
            }
            _ => None,
        };
        if let Some(r) = rel {
            out.push(r);
            i = j + 1;
        } else {
            i += 1;
        }
    }
    out
}

fn describe(kb: &KnowledgeBase, intent: &Intent, hyps: &[String]) -> String {
    let n = |id: &str| kb.display(&Term::sym(id));
    let mut s = match intent {
        Intent::Implies { from, to } => format!("Does {} yield {}?", n(from), n(to)),
        Intent::Joint { from, to } => {
            format!("Do {} together yield {}?", from.iter().map(|f| n(f)).collect::<Vec<_>>().join(" and "), n(to))
        }
        Intent::Consequences { of } => format!("What follows from {}?", n(of)),
        Intent::Constructions { of } => format!("What yields {}?", n(of)),
        Intent::Holds { of } => format!("Does {} follow from the hypotheses?", n(of)),
        Intent::Subset { a, b } => format!("Is {} contained in {}?", n(a), n(b)),
        Intent::Explain { of } => format!("What is {}?", n(of)),
        Intent::Worlds => "Which of Impagliazzo's worlds remain possible?".into(),
        Intent::Quantum { of } => format!("Is {} broken by quantum algorithms?", n(of)),
        Intent::Barriers { of } => format!("Which barriers constrain {}?", n(of)),
        Intent::WhatIf => "What follows from the hypotheses?".into(),
        Intent::Query => "Kurt Logic query".into(),
        Intent::Unknown => "Not understood; try a Kurt Logic query such as implies(owf, X).".into(),
    };
    if !hyps.is_empty() {
        let said: Vec<String> = hyps
            .iter()
            .map(|h| Term::parse(h).map_or_else(|_| h.clone(), |t| crate::maps::render_fact(kb, &t)))
            .collect();
        s.push_str(&format!(" Assuming: {}.", said.join("; ")));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kb() -> KnowledgeBase {
        KnowledgeBase::load().unwrap()
    }

    #[test]
    fn reads_common_questions() {
        let kb = kb();
        let i = interpret(&kb, "Does OWF imply PKE?");
        assert_eq!(i.intent, Intent::Implies { from: "owf".into(), to: "pke".into() });
        assert_eq!(i.query.as_deref(), Some("implies(owf, pke)"));

        let i = interpret(&kb, "Can we build public-key encryption from one-way functions?");
        assert_eq!(i.intent, Intent::Implies { from: "owf".into(), to: "pke".into() });

        let i = interpret(&kb, "Does iO plus one-way functions give public-key encryption?");
        assert_eq!(i.intent, Intent::Joint { from: vec!["io".into(), "owf".into()], to: "pke".into() });
        assert_eq!(i.query.as_deref(), Some("holds(pke)"));
        assert_eq!(i.hypotheses, vec!["holds(io)", "holds(owf)"]);
        let i = interpret(&kb, "Can we build PKE from iO and one-way functions?");
        assert_eq!(i.intent, Intent::Joint { from: vec!["io".into(), "owf".into()], to: "pke".into() });

        let i = interpret(&kb, "What does a PRG give?");
        assert_eq!(i.intent, Intent::Consequences { of: "prg".into() });

        let i = interpret(&kb, "How do we construct collision-resistant hash functions?");
        assert_eq!(i.intent, Intent::Constructions { of: "crhf".into() });

        let i = interpret(&kb, "Is BPP in PH?");
        assert_eq!(i.query.as_deref(), Some("subset(bpp, ph)"));

        let i = interpret(&kb, "If NP ⊆ BPP, does the polynomial hierarchy collapse?");
        assert_eq!(i.hypotheses, vec!["subset(np, bpp)"]);

        let i = interpret(&kb, "If P = NP, which worlds remain?");
        assert!(i.hypotheses.contains(&"subset(np, p)".to_string()));
        assert_eq!(i.intent, Intent::Worlds);

        let i = interpret(&kb, "Is Groth16 post-quantum?");
        assert_eq!(i.query.as_deref(), Some("quantum_vulnerable(groth16)"));

        let i = interpret(&kb, "What is iO?");
        assert_eq!(i.intent, Intent::Explain { of: "io".into() });

        let i = interpret(&kb, "Assuming LWE, does leveled FHE exist?");
        assert_eq!(i.hypotheses, vec!["holds(lwe)"]);
        assert_eq!(i.query.as_deref(), Some("holds(leveled_fhe)"));

        let i = interpret(&kb, "Suppose one-way functions exist but key agreement does not, which world are we in?");
        assert!(i.hypotheses.contains(&"holds(owf)".to_string()));
        assert!(i.hypotheses.contains(&"fails(key_agreement)".to_string()));

        let i = interpret(&kb, "implies_bb(owf, X)");
        assert_eq!(i.intent, Intent::Query);

        let i = interpret(&kb, "Is P ≠ NP?");
        assert_eq!(i.query.as_deref(), Some("not_subset(np, p)"));
    }

    #[test]
    fn reads_what_someone_assumes() {
        let kb = kb();
        let read =
            |text: &str| read_assumptions(&kb, text).map(|v| v.iter().map(Term::pretty).collect::<Vec<_>>().join("; "));
        assert_eq!(read("P = NP").as_deref(), Ok("subset(np, p)"));
        assert_eq!(read("P ≠ NP").as_deref(), Ok("not_subset(np, p)"));
        assert_eq!(read("iO and one-way functions exist").as_deref(), Ok("holds(io); holds(owf)"));
        assert_eq!(read("LWE is easy, holds(ddh)").as_deref(), Ok("fails(lwe); holds(ddh)"));
        assert_eq!(read("subset(np, bpp); OWF; one-way functions").as_deref(), Ok("subset(np, bpp); holds(owf)"));
        assert_eq!(read("").as_deref(), Ok(""));
        assert_eq!(read("P = NP, the moon is cheese"), Err("the moon is cheese".into()));
        assert_eq!(read("holds(X)"), Err("holds(X)".into()), "an assumption has no variables");
    }
}
