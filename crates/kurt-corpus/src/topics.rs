//! Classifies papers by the knowledge base: the concepts a paper is about,
//! the research areas those concepts belong to, and the knowledge-base facts
//! a paper is the source of.

use std::collections::BTreeMap;

use kurt_kb::{Kind, KnowledgeBase};
use kurt_kernel::Term;
use serde::Serialize;

use crate::paper::Paper;

/// A coarse research area, defined by concept tags.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Area {
    pub id: &'static str,
    pub name: &'static str,
    pub tags: &'static [&'static str],
}

pub const AREAS: [Area; 9] = [
    Area {
        id: "proofs",
        name: "SNARKs and proof systems",
        tags: &[
            "snark",
            "zk",
            "pcs",
            "folding",
            "sumcheck",
            "lookup",
            "proof-system",
            "recursion",
            "succinct",
            "fiat-shamir",
            "zkvm",
            "interactive",
            "transparent",
            "universal-setup",
            "extraction",
            "knowledge",
        ],
    },
    Area {
        id: "complexity",
        name: "Computational complexity",
        tags: &[
            "complexity",
            "tfnp",
            "meta-complexity",
            "derandomization",
            "hierarchy",
            "counting",
            "space",
            "fine-grained",
            "average-case",
            "randomized",
            "deterministic",
            "np-complete",
            "computability",
            "circuits",
        ],
    },
    Area {
        id: "foundations",
        name: "Foundations and Impagliazzo's worlds",
        tags: &[
            "minicrypt",
            "cryptomania",
            "obfustopia",
            "worlds",
            "barrier",
            "idealized",
            "rom",
            "standard",
            "non-falsifiable",
            "q-type",
            "tightness",
            "concrete-security",
            "games",
            "composition",
            "methodology",
        ],
    },
    Area {
        id: "quantum",
        name: "Post-quantum and quantum",
        tags: &["lattice", "post-quantum", "isogeny", "coding", "quantum", "quantum-sensitive"],
    },
    Area {
        id: "public_key",
        name: "Public-key cryptography, groups and pairings",
        tags: &[
            "pairing",
            "group",
            "number-theory",
            "public-key",
            "signature",
            "encryption",
            "pre-quantum",
            "algebraic",
        ],
    },
    Area { id: "obfuscation", name: "Obfuscation", tags: &["obfuscation"] },
    Area { id: "symmetric", name: "Symmetric primitives and hashing", tags: &["symmetric", "hash"] },
    Area {
        id: "protocols",
        name: "Protocols and multiparty computation",
        tags: &["mpc", "protocol", "protocols", "commitment", "setup"],
    },
    Area {
        id: "formal",
        name: "Formal verification",
        tags: &["proof-assistant", "symbolic", "automation", "implementation", "code"],
    },
];

pub fn area(id: &str) -> Option<&'static Area> {
    AREAS.iter().find(|a| a.id == id)
}

/// The areas a concept belongs to.
pub fn concept_areas(kb: &KnowledgeBase, concept: &str) -> Vec<&'static str> {
    let Some(c) = kb.concept(concept) else { return Vec::new() };
    let mut out: Vec<&'static str> =
        AREAS.iter().filter(|a| c.tags.iter().any(|t| a.tags.contains(&t.as_str()))).map(|a| a.id).collect();
    if out.is_empty() {
        out.extend(match c.kind {
            Kind::Class | Kind::Problem => Some("complexity"),
            Kind::World | Kind::Barrier => Some("foundations"),
            Kind::Tool => Some("formal"),
            Kind::Protocol => Some("protocols"),
            _ => None,
        });
    }
    out
}

/// Concepts mentioned in a paper's title, abstract and tags, by weight.
pub fn classify(kb: &KnowledgeBase, p: &Paper) -> Vec<(String, u32)> {
    let mut weight: BTreeMap<String, (u32, usize)> = BTreeMap::new();
    let mut add = |text: &str, w: u32, offset: usize| {
        if text.is_empty() {
            return;
        }
        let (_, mentions) = kb.lexicon().find(text);
        for m in mentions {
            let e = weight.entry(m.concept.clone()).or_insert((0, usize::MAX));
            e.0 += w;
            e.1 = e.1.min(offset + m.start);
        }
    };
    add(&p.title, 3, 0);
    add(&p.summary, 1, 10_000);
    add(&p.tags.join(". "), 2, 100_000);
    if let Some(key) = &p.kb_ref {
        for c in kb.concepts() {
            if c.refs.iter().any(|r| r == key) {
                let e = weight.entry(c.id.clone()).or_insert((0, usize::MAX));
                e.0 += 4;
                e.1 = 0;
            }
        }
        for f in facts_citing(kb, key) {
            for c in f.concepts {
                let e = weight.entry(c).or_insert((0, usize::MAX));
                e.0 += 2;
            }
        }
    }
    let mut out: Vec<(String, u32, usize)> = weight.into_iter().map(|(c, (w, pos))| (c, w, pos)).collect();
    out.sort_by(|a, b| b.1.cmp(&a.1).then(a.2.cmp(&b.2)));
    out.into_iter().take(16).map(|(c, w, _)| (c, w)).collect()
}

/// Areas of a classified paper: those with at least a third of the weight
/// of the strongest one.
pub fn areas_of(kb: &KnowledgeBase, topics: &[(String, u32)]) -> Vec<String> {
    let mut votes: BTreeMap<&'static str, u32> = BTreeMap::new();
    for (c, w) in topics {
        for a in concept_areas(kb, c) {
            *votes.entry(a).or_default() += w;
        }
    }
    let max = votes.values().copied().max().unwrap_or(0);
    let mut out: Vec<(&str, u32)> = votes.into_iter().filter(|(_, v)| *v * 3 >= max && *v > 0).collect();
    out.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    out.into_iter().map(|(a, _)| a.to_string()).collect()
}

/// Sets `topics` and `areas`.
pub fn annotate(kb: &KnowledgeBase, p: &mut Paper) {
    let topics = classify(kb, p);
    p.areas = areas_of(kb, &topics);
    p.topics = topics.into_iter().map(|(c, _)| c).collect();
}

/// A knowledge-base fact or rule whose source is a given paper.
#[derive(Clone, Debug, Serialize)]
pub struct CitingFact {
    pub id: String,
    /// The atom (or rule head) in Kurt Logic syntax.
    pub statement: String,
    /// A readable rendering with concept names.
    pub display: String,
    pub concepts: Vec<String>,
    pub rule: bool,
}

fn symbols(t: &Term, out: &mut Vec<String>) {
    match t {
        Term::Sym(s) => {
            if !out.iter().any(|x| x == s.as_ref()) {
                out.push(s.to_string());
            }
        }
        Term::App(_, args) => args.iter().for_each(|a| symbols(a, out)),
        _ => {}
    }
}

/// The facts and rules of the knowledge base that cite `key`.
pub fn facts_citing(kb: &KnowledgeBase, key: &str) -> Vec<CitingFact> {
    let mut out = Vec::new();
    let th = kb.theory();
    for f in th.facts() {
        if f.meta.cite.iter().any(|c| c == key) {
            let mut syms = Vec::new();
            symbols(&f.atom, &mut syms);
            syms.retain(|s| kb.concept(s).is_some());
            out.push(CitingFact {
                id: f.id.clone(),
                statement: f.atom.pretty(),
                display: describe(kb, &f.atom),
                concepts: syms,
                rule: false,
            });
        }
    }
    for r in th.rules() {
        if r.meta.cite.iter().any(|c| c == key) {
            let mut syms = Vec::new();
            symbols(&r.head, &mut syms);
            for b in &r.body {
                symbols(b, &mut syms);
            }
            syms.retain(|s| kb.concept(s).is_some());
            let body: Vec<String> = r.body.iter().map(Term::pretty).collect();
            out.push(CitingFact {
                id: r.id.clone(),
                statement: if body.is_empty() {
                    r.head.pretty()
                } else {
                    format!("{} :- {}", r.head.pretty(), body.join(", "))
                },
                display: describe(kb, &r.head),
                concepts: syms,
                rule: true,
            });
        }
    }
    out
}

/// "implies(owf, prg)" → "One-way functions → Pseudorandom generators".
fn describe(kb: &KnowledgeBase, t: &Term) -> String {
    match t {
        Term::App(f, args) if args.len() == 2 => {
            let (a, b) = (kb.display(&args[0]), kb.display(&args[1]));
            let rel = match f.as_ref() {
                "implies" => "implies",
                "implies_bb" => "implies (black-box)",
                "bb_separated" => "has no black-box construction of",
                "subset" => "is contained in",
                "proper_subset" => "is strictly contained in",
                "not_subset" => "is not contained in",
                "equal" | "equivalent" => "is equivalent to",
                "complement" => "has complement class",
                "complete" => "is complete for",
                "member" => "is a member of",
                "joint_implies" => "jointly imply",
                "barrier" => "is a barrier for",
                "based_on" => "is based on",
                "uses" => "uses",
                "formalized" => "is formalized in",
                "notion_implies" => "implies the notion",
                "has_notion" => "achieves",
                other => other,
            };
            format!("{a} {rel} {b}")
        }
        _ => kb.display(t),
    }
}
