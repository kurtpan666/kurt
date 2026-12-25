//! Knowledge-base critique of a paper: facts, claim checks, advice and
//! research directions. Everything returned here is either a kernel-checked
//! derivation or explicitly marked as unknown to the knowledge base.

use std::collections::{BTreeMap, BTreeSet};

use kurt_kb::maps::{noun, one_of, sentence};
use kurt_kb::reason::{Proof, decide, prove};
use kurt_kb::{AdviceTemplate, Kind, KnowledgeBase, Severity, Words};
use kurt_kernel::Term;
use kurt_logic::Model;
use serde::Serialize;

use crate::claims::{Claim, claim_sources};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    /// The knowledge base derives the implication.
    Known,
    /// A black-box separation rules it out (non-black-box techniques needed).
    Separated,
    /// The knowledge base can neither derive nor refute it.
    Open,
}

#[derive(Clone, Debug, Serialize)]
pub struct ClaimCheck {
    pub source: String,
    pub target: String,
    pub status: CheckStatus,
    pub severity: Severity,
    pub note: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proof: Option<Proof>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ClaimReport {
    pub claim: Claim,
    /// What the concepts and models of the claim are called.
    pub names: BTreeMap<String, String>,
    pub sources: Vec<String>,
    pub checks: Vec<ClaimCheck>,
}

/// A concept and what it is called.
#[derive(Clone, Debug, Serialize)]
pub struct Named {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct CitedRef {
    pub key: String,
    pub citation: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct AdviceItem {
    pub key: String,
    pub title: String,
    pub severity: Severity,
    pub category: String,
    pub text: String,
    pub term: String,
    pub refs: Vec<CitedRef>,
    pub proof: Proof,
    /// The proofs for the others when the advice lists several.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub more: Vec<Proof>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Direction {
    pub kind: String,
    pub title: String,
    pub text: String,
    pub concepts: Vec<Named>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proof: Option<Proof>,
}

/// A symbol for a claim id such as `theorem-3.1` → `theorem_3_1`.
pub fn claim_symbol(element: &str) -> String {
    let mut s: String =
        element.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect();
    if !s.chars().next().is_some_and(|c| c.is_ascii_lowercase()) {
        s.insert_str(0, "claim_");
    }
    s
}

fn atom(p: &str, args: &[&str]) -> Term {
    Term::app(p, args.iter().map(|a| Term::sym(a)).collect())
}

fn atom_str(p: &str, args: &[&str]) -> String {
    format!("{p}({})", args.join(", "))
}

pub fn check_claim(kb: &KnowledgeBase, claim: &Claim) -> ClaimReport {
    let sources = claim_sources(kb, &claim.assumptions, &claim.models);
    let mut checks = Vec::new();
    for z in &sources {
        for p in &claim.achieves {
            if z == p {
                continue;
            }
            let base = kb.base();
            let ((from, many), (to, _)) = (noun(kb, &Term::sym(z)), noun(kb, &Term::sym(p)));
            let sep = decide(kb, base, &atom("bb_separated", &[z, p]));
            let imp = decide(kb, base, &atom("implies", &[z, p]));
            let (status, severity, note, proof) = if sep.holds {
                let bb = claim.black_box == Some(true);
                (
                    CheckStatus::Separated,
                    if bb { Severity::Critical } else { Severity::Warning },
                    if bb {
                        format!("The claim advertises a black-box construction of {to} from {from}, but there is none.")
                    } else {
                        format!(
                            "There is no black-box construction of {to} from {from}; the proof must be non-black-box or use more than it states."
                        )
                    },
                    sep.proof,
                )
            } else if imp.holds {
                (
                    CheckStatus::Known,
                    Severity::Info,
                    format!(
                        "Consistent with known results: {from} already {} {to}.",
                        if many { "yield" } else { "yields" }
                    ),
                    imp.proof,
                )
            } else {
                (
                    CheckStatus::Open,
                    Severity::Suggestion,
                    format!(
                        "The knowledge base neither derives nor refutes {to} from {from}: a new implication, or one Kurt does not know yet."
                    ),
                    None,
                )
            };
            checks.push(ClaimCheck { source: z.clone(), target: p.clone(), status, severity, note, proof });
        }
    }
    checks.extend(construction_checks(kb, claim));
    let named = claim.assumptions.iter().chain(&claim.achieves).chain(&claim.models);
    let names = named.map(|id| (id.clone(), kb.display(&Term::sym(id)))).collect();
    ClaimReport { claim: claim.clone(), names, sources, checks }
}

/// The arguments `b` of base facts `pred(c, b)`.
fn facts_about(kb: &KnowledgeBase, pred: &str, c: &str) -> Vec<String> {
    let subject = Term::sym(c);
    let mut out = Vec::new();
    for e in kb.base().entries() {
        if e.atom.functor() == Some((pred, 2)) && e.atom.args()[0] == subject {
            let Term::Sym(b) = &e.atom.args()[1] else { continue };
            let b = b.to_string();
            if !out.contains(&b) {
                out.push(b);
            }
        }
    }
    out
}

/// Claims about named constructions ("the Fiat-Shamir transform of Schnorr
/// is EUF-CMA under DL in the ROM") are checked against what the knowledge
/// base records of the construction: what it achieves, what its proof
/// reduces to, and the model the proof lives in.
fn construction_checks(kb: &KnowledgeBase, claim: &Claim) -> Vec<ClaimCheck> {
    let mut out = Vec::new();
    let base = kb.base();
    let name = |x: &str| noun(kb, &Term::sym(x)).0;
    for c in &claim.subjects {
        let bases = facts_about(kb, "based_on", c);
        if bases.is_empty() {
            continue;
        }
        let models = facts_about(kb, "proved_in", c);
        // "The Schnorr signature scheme is EUF-CMA secure": the primitive is
        // in the construction's name, and the claim is that it achieves it.
        let targets = if claim.achieves.is_empty() { facts_about(kb, "achieves", c) } else { claim.achieves.clone() };
        for p in &targets {
            if !kb.holds(&atom("achieves", &[c, p])) {
                continue;
            }
            // The assumption of one of the known proofs must follow from one
            // that the statement makes.
            let met = bases.iter().find_map(|b| {
                let gives = |a: &&String| *a == b || kb.holds(&atom("implies", &[a, b]));
                claim.assumptions.iter().find(gives).map(|a| (a, b))
            });
            // The standard model goes without saying.
            let known_in = |m: &String| m == "standard_model" || claim.models.contains(m);
            let in_model = models.is_empty() || models.iter().any(known_in);
            let models_text = models.iter().map(|m| name(m)).collect::<Vec<_>>().join(" or ");
            // "BLS signatures are digital signatures", "Groth16 is a zkSNARK".
            let (it, many) = noun(kb, &Term::sym(c));
            let (is, what) = if many { ("are", name(p)) } else { ("is", one_of(kb, &Term::sym(p))) };
            let check = if let Some((a, b)) = met {
                let d = decide(kb, base, &atom("construction_from", &[c, p, a]));
                if !d.holds {
                    continue;
                }
                if in_model {
                    let model = if models.is_empty() { String::new() } else { format!(" in {models_text}") };
                    ClaimCheck {
                        source: c.clone(),
                        target: p.clone(),
                        status: CheckStatus::Known,
                        severity: Severity::Info,
                        note: format!(
                            "Consistent with known results: {it} {is} {what} whose proof reduces to {}{model}.",
                            name(b)
                        ),
                        proof: d.proof,
                    }
                } else {
                    ClaimCheck {
                        source: c.clone(),
                        target: p.clone(),
                        status: CheckStatus::Open,
                        severity: Severity::Warning,
                        note: format!(
                            "The known proof that {it} {is} {what} lives in {models_text}, which the statement does not name: a proof without it would be a new result, or the model is implicit."
                        ),
                        proof: d.proof,
                    }
                }
            } else {
                let known: Vec<String> = bases.iter().map(|b| name(b)).collect();
                ClaimCheck {
                    source: c.clone(),
                    target: p.clone(),
                    status: CheckStatus::Open,
                    severity: Severity::Suggestion,
                    note: format!(
                        "{} {is} known to be {what} under {}, which the statement's assumptions do not imply: a weaker assumption than the known proof, or an assumption left implicit.",
                        sentence(&it),
                        known.join(" or ")
                    ),
                    proof: None,
                }
            };
            out.push(check);
        }
    }
    out
}

/// Renders every `advise(T)` fact of `model` with its template.
pub fn advice(kb: &KnowledgeBase, model: &Model) -> Vec<AdviceItem> {
    let mut found: Vec<(&AdviceTemplate, Vec<(&Term, usize)>)> = Vec::new();
    let mut seen = BTreeSet::new();
    for (id, e) in model.entries().iter().enumerate() {
        let Some(("advise", 1)) = e.atom.functor() else { continue };
        let t = &e.atom.args()[0];
        if !seen.insert(t.clone()) {
            continue;
        }
        let Some(tpl) = t.functor().and_then(|(key, _)| kb.advice_templates().get(key)) else { continue };
        let but_last = |t: &Term| t.args().split_last().map(|(_, init)| init.to_vec());
        let same = |(other, terms): &&mut (&AdviceTemplate, Vec<(&Term, usize)>)| {
            tpl.list.is_some() && other.key == tpl.key && but_last(terms[0].0) == but_last(t)
        };
        match found.iter_mut().find(same) {
            Some((_, terms)) => terms.push((t, id)),
            None => found.push((tpl, vec![(t, id)])),
        }
    }
    let mut out = Vec::new();
    for (tpl, terms) in found {
        let (t, id) = terms[0];
        let mut args: Vec<Words> = t.args().iter().map(|a| Words::of(kb, a)).collect();
        if let (Some(with), Some(last)) = (&tpl.list, args.last_mut()) {
            let all: Vec<Words> = terms.iter().filter_map(|(t, _)| Some(Words::of(kb, t.args().last()?))).collect();
            *last = Words::listed(&all, with);
        }
        let refs = tpl
            .refs
            .iter()
            .filter_map(|r| kb.reference(r).map(|x| CitedRef { key: r.clone(), citation: x.citation() }))
            .collect();
        out.push(AdviceItem {
            key: tpl.key.clone(),
            title: AdviceTemplate::fill(&tpl.title, &args),
            severity: tpl.severity,
            category: tpl.category.clone(),
            text: AdviceTemplate::fill(&tpl.text, &args),
            term: t.pretty(),
            refs,
            proof: prove(kb, model, id),
            more: terms[1..].iter().map(|(_, id)| prove(kb, model, *id)).collect(),
        });
    }
    out.sort_by(|a, b| b.severity.cmp(&a.severity).then(a.title.cmp(&b.title)));
    out
}

/// Research directions suggested by the claims and the concepts mentioned.
pub fn directions(kb: &KnowledgeBase, claims: &[ClaimReport], mentioned: &[String]) -> Vec<Direction> {
    let base = kb.base();
    let mut out = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let title = |id: &str| kb.display(&Term::sym(id));
    let name = |id: &str| noun(kb, &Term::sym(id)).0;
    let named = |id: &str| Named { id: id.to_string(), name: title(id) };

    for r in claims {
        for a in &r.claim.assumptions {
            if kb.concept(a).is_none_or(|c| c.kind != Kind::Assumption) {
                continue;
            }
            for t in base.facts_of("implies", 2) {
                let (Term::Sym(x), Term::Sym(b)) = (&t.args()[0], &t.args()[1]) else { continue };
                if x.as_ref() != a.as_str() || kb.concept(b).is_none_or(|c| c.kind != Kind::Assumption) {
                    continue;
                }
                for p in &r.claim.achieves {
                    let key = format!("weaker:{b}:{p}");
                    if !seen.insert(key) {
                        continue;
                    }
                    let known = base.holds(&atom("implies", &[b, p]));
                    let sep = base.holds(&atom("bb_separated", &[b, p]));
                    let verdict = if known {
                        "already known"
                    } else if sep {
                        "ruled out for black-box constructions"
                    } else {
                        "not known to Kurt: a candidate research question"
                    };
                    out.push(Direction {
                        kind: "weaker_assumption".into(),
                        title: format!("{} from the weaker {}?", sentence(&name(p)), name(b)),
                        text: format!(
                            "{} implies {}, so basing {} on {} would strengthen the result ({verdict}).",
                            title(a),
                            name(b),
                            name(p),
                            name(b)
                        ),
                        concepts: vec![named(b), named(p)],
                        proof: None,
                    });
                }
            }
        }
        for n in &r.claim.notions {
            for t in base.facts_of("notion_implies", 2) {
                let (Term::Sym(m), Term::Sym(x)) = (&t.args()[0], &t.args()[1]) else { continue };
                if x.as_ref() != n.as_str() || r.claim.notions.iter().any(|k| k == m.as_ref()) {
                    continue;
                }
                let key = format!("notion:{m}");
                if !seen.insert(key) {
                    continue;
                }
                out.push(Direction {
                    kind: "stronger_notion".into(),
                    title: format!("Strengthen {} to {}?", name(n), name(m)),
                    text: format!(
                        "{} implies {}; achieving the stronger notion would subsume the result.",
                        title(m),
                        name(n)
                    ),
                    concepts: vec![named(m), named(n)],
                    proof: None,
                });
            }
        }
        for p in &r.claim.achieves {
            let owf_sep = base.holds(&atom("bb_separated", &["owf", p]));
            let owf_known = base.holds(&atom("implies", &["owf", p]));
            let key = format!("minimal:{p}");
            if owf_sep || owf_known || !seen.insert(key) {
                continue;
            }
            let many = noun(kb, &Term::sym(p)).1;
            out.push(Direction {
                kind: "minimal_assumption".into(),
                title: format!("{} {} in Minicrypt?", if many { "Are" } else { "Is" }, name(p)),
                text: format!(
                    "Kurt knows neither a construction of {} from one-way functions nor a black-box separation. Settling this places the primitive in Impagliazzo's map.",
                    name(p)
                ),
                concepts: vec![named("owf"), named(p)],
                proof: None,
            });
        }
        for p in &r.claim.achieves {
            for t in base.facts_of("achieves", 2) {
                let (Term::Sym(c), Term::Sym(x)) = (&t.args()[0], &t.args()[1]) else { continue };
                if x.as_ref() != p.as_str() || mentioned.iter().any(|m| m == c.as_ref()) {
                    continue;
                }
                let key = format!("related:{c}");
                if !seen.insert(key) {
                    continue;
                }
                out.push(Direction {
                    kind: "related_construction".into(),
                    title: format!("Compare with {}", name(c)),
                    text: format!("{} is another known instance of {}.", title(c), name(p)),
                    concepts: vec![named(c), named(p)],
                    proof: base.lookup(t).map(|id| prove(kb, base, id)),
                });
            }
        }
    }

    let mentioned_set: BTreeSet<&String> = mentioned.iter().collect();
    let mut questions: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for t in base.facts_of("concerns", 2) {
        let (Term::Sym(q), Term::Sym(c)) = (&t.args()[0], &t.args()[1]) else { continue };
        if mentioned_set.contains(&c.to_string()) {
            questions.entry(q.to_string()).or_default().push(c.to_string());
        }
    }
    for (q, cs) in questions {
        let Some(concept) = kb.concept(&q) else { continue };
        out.push(Direction {
            kind: "open_question".into(),
            title: concept.name.clone(),
            text: concept.summary.clone(),
            concepts: std::iter::once(&q).chain(&cs).map(|id| named(id)).collect(),
            proof: None,
        });
    }
    out
}

pub(crate) fn hypothesis_strings(facts: &[(String, Vec<String>)]) -> Vec<String> {
    facts.iter().map(|(p, args)| atom_str(p, &args.iter().map(String::as_str).collect::<Vec<_>>())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::claims::extract_claim;

    fn check(statement: &str) -> Vec<ClaimCheck> {
        let kb = KnowledgeBase::load().unwrap();
        let claim = extract_claim(&kb, "theorem-1", statement);
        check_claim(&kb, &claim).checks
    }

    #[test]
    fn named_constructions_are_checked() {
        // As proven: DL in the random oracle model, with a certificate.
        let c = check(
            "In the random oracle model, the Schnorr signature scheme is EUF-CMA secure under the discrete logarithm assumption.",
        );
        let s = c.iter().find(|x| x.source == "schnorr").expect("a check of Schnorr");
        assert_eq!(s.status, CheckStatus::Known);
        assert!(s.proof.as_ref().is_some_and(|p| p.verified));

        // Without the model the known proof needs.
        let c = check("The Schnorr signature scheme is EUF-CMA secure under the discrete logarithm assumption.");
        let s = c.iter().find(|x| x.source == "schnorr").expect("a check of Schnorr");
        assert_eq!((s.status, s.severity), (CheckStatus::Open, Severity::Warning), "{}", s.note);

        // From less than the known proof uses: ElGamal needs DDH, not just DL.
        let c = check("The ElGamal encryption scheme is IND-CPA secure under the discrete logarithm assumption.");
        let s = c.iter().find(|x| x.source == "elgamal").expect("a check of ElGamal");
        assert_eq!((s.status, s.severity), (CheckStatus::Open, Severity::Suggestion), "{}", s.note);
        let c = check("The ElGamal encryption scheme is IND-CPA secure under the DDH assumption.");
        assert!(c.iter().any(|x| x.source == "elgamal" && x.status == CheckStatus::Known));

        // One of two known proofs is enough.
        let c = check("In the CRS model, Groth-Sahai proofs are NIZKs under the SXDH assumption.");
        let s = c.iter().find(|x| x.source == "groth_sahai").expect("a check of Groth-Sahai");
        assert_eq!(s.status, CheckStatus::Known, "{}", s.note);
        let c = check("In the CRS model, Groth-Sahai proofs are NIZKs under the DDH assumption.");
        let s = c.iter().find(|x| x.source == "groth_sahai").expect("a check of Groth-Sahai");
        assert_eq!((s.status, s.severity), (CheckStatus::Open, Severity::Suggestion), "{}", s.note);
        assert!(
            s.note.starts_with(
                "Groth-Sahai proofs are known to be NIZKs for NP under symmetric external Diffie-Hellman or decision linear,"
            ),
            "{}",
            s.note
        );
    }
}
