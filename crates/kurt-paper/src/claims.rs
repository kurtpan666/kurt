//! From text to structured claims.
//!
//! A theorem statement is split into a premise ("Assuming ...", "If ...,
//! then", "under the ... assumption", "in the random oracle model") and a
//! conclusion. Concepts recognised in the premise that are assumptions or
//! primitives become the claim's assumptions; primitives, notions and
//! constructions in the conclusion are what it achieves. The extraction is
//! heuristic and every claim records the text it came from, so a reader can
//! correct it before Kurt reasons about it.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use kurt_kb::{Kind, KnowledgeBase, Mention};
use regex::Regex;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Claim {
    /// Element the claim was extracted from (e.g. `theorem-3`).
    pub element: String,
    pub assumptions: Vec<String>,
    pub achieves: Vec<String>,
    pub notions: Vec<String>,
    pub models: Vec<String>,
    /// Named constructions the statement is about.
    pub subjects: Vec<String>,
    /// Named constructions the statement builds on.
    pub uses: Vec<String>,
    /// `Some(true)` for an advertised black-box construction,
    /// `Some(false)` for an explicitly non-black-box one.
    pub black_box: Option<bool>,
    pub qualifiers: Vec<String>,
    pub premise: String,
    pub conclusion: String,
}

impl Claim {
    pub fn is_empty(&self) -> bool {
        self.assumptions.is_empty() && self.achieves.is_empty() && self.notions.is_empty()
    }
}

static PREMISE_THEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:if|assuming|assume|suppose|under|let|given)\b(?P<p>.*?)(?:,\s*then\b|\bthen\b)(?P<c>.*)$")
        .expect("valid regex")
});

static PREMISE_COMMA: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:assuming|under|given|in the)\b(?P<p>[^,]{3,240}),(?P<c>.*)$").expect("valid regex")
});

static ASSUMPTION_CUE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:assuming|under|based on|from|if|relies on|hardness of|reduces? to|secure under|secure assuming|given)\b").expect("valid regex")
});

/// Extracts a claim from a theorem-like statement.
pub fn extract_claim(kb: &KnowledgeBase, element: &str, statement: &str) -> Claim {
    let (norm, mentions) = kb.lexicon().find(statement);
    let (premise, conclusion) = split_premise(&norm);
    let premise_end = premise.as_ref().map(|p| p.len()).unwrap_or(0);
    // Offsets of the premise within the normalised statement.
    let premise_range = premise.as_ref().and_then(|p| norm.find(p.as_str()).map(|start| start..start + premise_end));

    let mut c = Claim {
        element: element.to_string(),
        premise: premise.clone().unwrap_or_default(),
        conclusion: conclusion.clone(),
        ..Claim::default()
    };
    let lower = norm.to_lowercase();
    if lower.contains("non-black-box") || lower.contains("non black-box") || lower.contains("nonblack-box") {
        c.black_box = Some(false);
    } else if lower.contains("black-box") || lower.contains("black box") {
        c.black_box = Some(true);
    }
    for q in [
        "tight",
        "statistical",
        "perfect",
        "computational",
        "adaptive",
        "selective",
        "post-quantum",
        "concrete",
        "unconditional",
    ] {
        if lower.contains(q) {
            c.qualifiers.push(q.to_string());
        }
    }

    for m in &mentions {
        let Some(concept) = kb.concept(&m.concept) else { continue };
        let in_premise = premise_range.as_ref().is_some_and(|r| r.contains(&m.start));
        let cued = cued_as_assumption(&norm, m);
        match concept.kind {
            Kind::Model => push(&mut c.models, &m.concept),
            Kind::Assumption => {
                if in_premise || cued || premise.is_none() {
                    push(&mut c.assumptions, &m.concept);
                }
            }
            Kind::Primitive => {
                if in_premise || cued {
                    push(&mut c.assumptions, &m.concept);
                } else {
                    push(&mut c.achieves, &m.concept);
                }
            }
            Kind::Construction | Kind::Protocol => {
                if in_premise || cued {
                    push(&mut c.uses, &m.concept);
                } else {
                    push(&mut c.subjects, &m.concept);
                }
            }
            Kind::Notion if !in_premise => push(&mut c.notions, &m.concept),
            _ => {}
        }
    }
    // A primitive that is both assumed and achieved is assumed.
    c.achieves.retain(|a| !c.assumptions.contains(a));
    refine(kb, &mut c);
    c
}

fn push(v: &mut Vec<String>, id: &str) {
    if !v.iter().any(|x| x == id) {
        v.push(id.to_string());
    }
}

fn split_premise(s: &str) -> (Option<String>, String) {
    let t = s.trim();
    if let Some(c) = PREMISE_THEN.captures(t) {
        return (Some(c["p"].trim().to_string()), c["c"].trim().to_string());
    }
    if let Some(c) = PREMISE_COMMA.captures(t) {
        return (Some(c["p"].trim().to_string()), c["c"].trim().to_string());
    }
    // "X is secure under the DDH assumption" / "... assuming LWE".
    if let Some(m) = ASSUMPTION_CUE.find(t)
        && m.start() > 10
    {
        return (Some(t[m.start()..].to_string()), t[..m.start()].to_string());
    }
    (None, t.to_string())
}

/// An assumption-like cue ("under", "assuming", "from") shortly before the mention.
fn cued_as_assumption(text: &str, m: &Mention) -> bool {
    let start = m.start.saturating_sub(48);
    let mut s = start;
    while !text.is_char_boundary(s) {
        s += 1;
    }
    let window = &text[s..m.start];
    ASSUMPTION_CUE.is_match(window) && !window.contains('.')
}

/// Upgrades primitives by the notions achieved (PKE + IND-CCA2 → CCA-secure
/// PKE), using the `refines` metadata of concepts.
fn refine(kb: &KnowledgeBase, c: &mut Claim) {
    let mut upgraded = Vec::new();
    for concept in kb.concepts() {
        if let Some(r) = &concept.refines
            && c.achieves.contains(&r.base)
            && c.notions.contains(&r.notion)
        {
            upgraded.push((r.base.clone(), concept.id.clone()));
        }
    }
    for (base, to) in upgraded {
        c.achieves.retain(|a| a != &base);
        push(&mut c.achieves, &to);
    }
}

/// For a set of assumptions, the concepts Z such that every assumption
/// follows from Z by black-box constructions. Used to apply black-box
/// separations to multi-assumption claims soundly.
pub fn claim_sources(kb: &KnowledgeBase, assumptions: &[String], models: &[String]) -> Vec<String> {
    let mut items: Vec<String> = assumptions.to_vec();
    if models.iter().any(|m| m == "rom" || m == "qrom") {
        items.push("random_oracle".into());
    }
    if items.is_empty() {
        return Vec::new();
    }
    let mut out = BTreeSet::new();
    for z in &items {
        if items.iter().all(|a| kb.bb_implies(z, a)) {
            out.insert(z.clone());
        }
    }
    out.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kb() -> KnowledgeBase {
        KnowledgeBase::load().unwrap()
    }

    #[test]
    fn extracts_premise_and_conclusion() {
        let kb = kb();
        let c = extract_claim(
            &kb,
            "theorem-3",
            "Assuming one-way functions exist, there is a fully black-box construction of public-key encryption that is IND-CPA secure.",
        );
        assert_eq!(c.assumptions, vec!["owf"]);
        assert_eq!(c.achieves, vec!["pke"]);
        assert_eq!(c.notions, vec!["ind_cpa"]);
        assert_eq!(c.black_box, Some(true));

        let c = extract_claim(
            &kb,
            "theorem-1",
            "The scheme is an IND-CCA2 secure public-key encryption scheme under the DDH assumption.",
        );
        assert_eq!(c.assumptions, vec!["ddh"]);
        assert_eq!(c.achieves, vec!["pke_cca"]);

        let c = extract_claim(
            &kb,
            "theorem-2",
            "In the random oracle model, the Fiat-Shamir transform of the Schnorr identification protocol is an EUF-CMA secure signature scheme under the discrete logarithm assumption.",
        );
        assert_eq!(c.models, vec!["rom"]);
        assert_eq!(c.assumptions, vec!["dl"]);
        assert_eq!(c.achieves, vec!["signature"]);
        assert_eq!(c.subjects, vec!["fiat_shamir", "schnorr"]);
    }

    #[test]
    fn sources_respect_black_box_closure() {
        let kb = kb();
        assert_eq!(claim_sources(&kb, &["owf".into()], &["rom".into()]), vec!["random_oracle"]);
        assert_eq!(claim_sources(&kb, &["owf".into(), "lwe".into()], &[]), vec!["lwe"]);
        assert_eq!(claim_sources(&kb, &["ddh".into(), "lwe".into()], &[]), Vec::<String>::new());
    }
}
