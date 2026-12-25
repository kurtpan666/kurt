//! Question answering with certificates.
//!
//! Every answer is accompanied by a certificate that has been re-checked by
//! the kernel before it is returned; an answer whose certificate fails the
//! check is reported as such rather than silently dropped.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Instant;

use kurt_kernel::{Certificate, Checked, Fact, Justification, Subst, Term};
use kurt_logic::{Diagnostic, EngineError, FactId, Model, WhyNot, parse_query, why_not};
use serde::Serialize;

use crate::KnowledgeBase;
use crate::card::list;
use crate::maps::noun;
use crate::verdict::{Around, Decision, around, behind};

#[derive(Clone, Debug, Serialize)]
pub struct Proof {
    pub goal: Term,
    pub pretty: String,
    pub certificate: Certificate,
    pub verified: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kernel: Option<Checked>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The derivation uses at least one hypothesis.
    pub conditional: bool,
    pub citations: Vec<String>,
    pub text: String,
    /// The certificate's lines in readable form.
    pub steps: Vec<ProofStep>,
    /// Independent derivations of the same goal (each kernel-checked).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub alternatives: Vec<Proof>,
}

/// One line of a certificate, for display.
#[derive(Clone, Debug, Serialize)]
pub struct ProofStep {
    /// The atom in Kurt Logic syntax.
    pub atom: String,
    /// A sentence with concept names.
    pub text: String,
    /// `axiom`, `hypothesis`, `builtin` or `rule`.
    pub by: &'static str,
    /// The fact or rule used.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Lines (0-based) discharging the rule's premises.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub from: Vec<usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cite: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Readable steps of a certificate.
pub fn steps_of(kb: &KnowledgeBase, cert: &Certificate) -> Vec<ProofStep> {
    cert.lines
        .iter()
        .map(|l| {
            let (by, name, from, meta) = match &l.by {
                Justification::Axiom { fact } => {
                    ("axiom", Some(fact.clone()), Vec::new(), kb.theory().fact(fact).map(|f| &f.meta))
                }
                Justification::Hypothesis => ("hypothesis", None, Vec::new(), None),
                Justification::Builtin => ("builtin", None, Vec::new(), None),
                Justification::Rule { rule, from, .. } => {
                    ("rule", Some(rule.clone()), from.clone(), kb.theory().rule(rule).map(|r| &r.meta))
                }
            };
            ProofStep {
                atom: l.atom.pretty(),
                text: crate::maps::render_fact(kb, &l.atom),
                by,
                name,
                from,
                cite: meta.map(|m| m.cite.clone()).unwrap_or_default(),
                note: meta.and_then(|m| m.note.clone()),
            }
        })
        .collect()
}

#[derive(Clone, Debug, Serialize)]
pub struct Binding {
    pub term: Term,
    pub label: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Answer {
    pub bindings: BTreeMap<String, Binding>,
    pub proofs: Vec<Proof>,
}

#[derive(Clone, Debug, Serialize)]
pub struct AskResponse {
    pub query: Vec<Term>,
    pub hypotheses: Vec<Term>,
    pub answers: Vec<Answer>,
    pub truncated: bool,
    /// How a question without variables was decided.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decision: Option<Decision>,
    /// What is known around one that has no derivation, and what a
    /// construction rests on that is secure.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub around: Option<Around>,
    pub contradictions: Vec<Proof>,
    pub facts: usize,
    pub elapsed_ms: f64,
}

#[derive(Debug, thiserror::Error)]
pub enum AskError {
    #[error("{0}")]
    Parse(#[from] Diagnostic),
    #[error("{0}")]
    Engine(#[from] EngineError),
    #[error("hypothesis `{0}`: {1}")]
    Hypothesis(String, String),
}

/// Parses hypotheses written as ground atoms, e.g. `subset(np, bpp)`.
pub fn parse_hypotheses(hyps: &[String]) -> Result<Vec<Term>, AskError> {
    let mut out = Vec::new();
    for h in hyps {
        let h = h.trim();
        if h.is_empty() {
            continue;
        }
        let goals = parse_query(h).map_err(|e| AskError::Hypothesis(h.to_string(), e.message))?;
        for g in goals {
            if !g.is_ground() {
                return Err(AskError::Hypothesis(h.to_string(), "hypotheses must be ground (no variables)".into()));
            }
            out.push(g);
        }
    }
    Ok(out)
}

pub fn ask(kb: &KnowledgeBase, query: &str, hyps: &[String], limit: usize) -> Result<AskResponse, AskError> {
    let start = Instant::now();
    let goals = parse_query(query)?;
    let hypotheses = parse_hypotheses(hyps)?;
    let model = kb.model_with(&hypotheses)?;
    let limit = limit.clamp(1, 1000);
    let raw = model.query(&goals, limit + 1);
    let truncated = raw.len() > limit;
    let mut answers: Vec<Answer> = raw
        .into_iter()
        .take(limit)
        .map(|a| Answer {
            bindings: a
                .bindings
                .iter()
                .map(|(v, t)| (v.to_string(), Binding { term: t.clone(), label: kb.display(t) }))
                .collect(),
            proofs: a.facts.iter().map(|&f| prove_with_alternatives(kb, &model, f, 3)).collect(),
        })
        .collect();
    let (decision, around) = match () {
        () if !goals.iter().all(Term::is_ground) => (None, None),
        () if !answers.is_empty() => (Some(Decision::Yes), behind(kb, &model, &goals)),
        () => around(kb, &model, &goals).map(|(d, a)| (Some(d), Some(a))).unwrap_or_default(),
    };
    answers.extend(jointly(kb, &model, &goals, answers.is_empty()));
    Ok(AskResponse {
        query: goals,
        contradictions: contradictions(kb, &model),
        hypotheses,
        answers,
        truncated,
        decision,
        around,
        facts: model.len(),
        elapsed_ms: start.elapsed().as_secs_f64() * 1000.0,
    })
}

/// What takes several things at once, for a list of what gives something or
/// of what something gives: no single thing is known to give fully homomorphic
/// encryption, but a leveled one and circular security do, and obfuscation
/// gives little without one-way functions. `bare` says that there is no other
/// answer.
fn jointly(kb: &KnowledgeBase, model: &Model, goals: &[Term], bare: bool) -> Vec<Answer> {
    let Some((goal, others)) = goals.split_first() else { return Vec::new() };
    let (Some(("implies", 2)), [from, to]) = (goal.functor(), goal.args()) else { return Vec::new() };
    let implies = |x: &Term, y: &Term| Term::app("implies", vec![x.clone(), y.clone()]);
    let gives = |x: &Term, y: &Term| x == y || model.holds(&implies(x, y));
    let is_joint = |f: &&Fact| f.atom.functor() == Some(("joint_implies", 2));
    let joint: Vec<(&Term, &[Term], &Term)> = kb
        .theory()
        .facts()
        .iter()
        .filter(is_joint)
        .map(|f| (&f.atom, f.atom.args()[0].args(), &f.atom.args()[1]))
        .collect();
    // Two things that do it need no third one.
    let covered = |parts: &[Term], y: &Term| {
        joint.iter().any(|(_, p, z)| z == &y && p.len() < parts.len() && p.iter().all(|t| parts.contains(t)))
    };
    // What else is asked of the thing that is looked for.
    let fits = |v: &Arc<str>, t: &Term| {
        let named = Subst::from([(v.clone(), t.clone())]);
        others.iter().all(|g| model.holds(&g.apply(&named)))
    };
    let row = |v: &Arc<str>, term: &Term, label: String, atoms: &[Term]| {
        let proof = |t: &Term| model.lookup(t).map(|id| prove_with_alternatives(kb, model, id, 3));
        let bindings = BTreeMap::from([(v.to_string(), Binding { term: term.clone(), label })]);
        Answer { bindings, proofs: atoms.iter().filter_map(proof).collect() }
    };
    match (from, to) {
        (Term::Var(v), y) if y.is_ground() => {
            let does = |parts: &[Term], z: &Term| {
                gives(z, y)
                    && !parts.iter().any(|p| gives(p, y))
                    && !covered(parts, z)
                    && (bare || parts.iter().all(|p| fits(v, p)))
            };
            // What gives something that gives it is told if nothing else is.
            let known = !bare || joint.iter().any(|(_, parts, z)| *z == y && does(parts, z));
            joint
                .iter()
                .filter(|(_, parts, z)| does(parts, z) && (*z == y || !known))
                .map(|(fact, _, z)| {
                    let mut atoms = vec![(*fact).clone()];
                    atoms.extend((*z != y).then(|| implies(z, y)));
                    let both = &fact.args()[0];
                    row(v, both, kb.display(both), &atoms)
                })
                .collect()
        }
        (x, Term::Var(v)) if x.is_ground() => joint
            .iter()
            .filter(|(_, parts, z)| parts.contains(x) && !gives(x, z) && !covered(parts, z) && fits(v, z))
            .map(|(fact, parts, z)| {
                let with: Vec<String> = parts.iter().filter(|p| *p != x).map(|p| noun(kb, p).0).collect();
                row(v, z, format!("{}, with {}", kb.display(z), list(&with)), &[(*fact).clone()])
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Proofs of every contradiction in `model`.
pub fn contradictions(kb: &KnowledgeBase, model: &Model) -> Vec<Proof> {
    model.contradictions().into_iter().map(|f| prove(kb, model, f)).collect()
}

/// Builds and kernel-checks the certificate for fact `id`.
pub fn prove(kb: &KnowledgeBase, model: &Model, id: FactId) -> Proof {
    let cert = model.certificate(id);
    wrap(kb, model, id, cert)
}

/// The recorded proof of `id` plus up to `n - 1` alternative derivations.
pub fn prove_with_alternatives(kb: &KnowledgeBase, model: &Model, id: FactId, n: usize) -> Proof {
    let mut certs = model.alternative_certificates(id, n.max(1)).into_iter();
    let first = certs.next().unwrap_or_else(|| model.certificate(id));
    let mut p = wrap(kb, model, id, first);
    p.alternatives = certs.map(|c| wrap(kb, model, id, c)).collect();
    p
}

fn wrap(kb: &KnowledgeBase, model: &Model, id: FactId, cert: Certificate) -> Proof {
    let goal = model.entry(id).atom.clone();
    let checked = kb.check(&cert);
    let citations = citations_of(kb, &cert);
    let text = cert.render_text();
    let steps = steps_of(kb, &cert);
    match checked {
        Ok(ok) => Proof {
            pretty: goal.pretty(),
            goal,
            conditional: !ok.unconditional(),
            verified: true,
            kernel: Some(ok),
            error: None,
            certificate: cert,
            citations,
            text,
            steps: steps.clone(),
            alternatives: Vec::new(),
        },
        Err(e) => Proof {
            pretty: goal.pretty(),
            goal,
            conditional: model.depends_on_hypotheses(id),
            verified: false,
            kernel: None,
            error: Some(e.to_string()),
            certificate: cert,
            citations,
            text,
            steps: steps.clone(),
            alternatives: Vec::new(),
        },
    }
}

/// Bibliography keys cited by the facts and rules a certificate uses.
pub fn citations_of(kb: &KnowledgeBase, cert: &Certificate) -> Vec<String> {
    let mut keys = BTreeSet::new();
    for line in &cert.lines {
        let meta = match &line.by {
            Justification::Axiom { fact } => kb.theory().fact(fact).map(|f| &f.meta),
            Justification::Rule { rule, .. } => kb.theory().rule(rule).map(|r| &r.meta),
            _ => None,
        };
        if let Some(m) = meta {
            keys.extend(m.cite.iter().cloned());
        }
    }
    keys.into_iter().collect()
}

/// Whether a ground atom holds under hypotheses, with a proof or an
/// explanation.
#[derive(Clone, Debug, Serialize)]
pub struct Verdict {
    pub atom: Term,
    pub holds: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proof: Option<Proof>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why_not: Option<WhyNot>,
}

pub fn decide(kb: &KnowledgeBase, model: &Model, atom: &Term) -> Verdict {
    match model.lookup(atom) {
        Some(id) => Verdict { atom: atom.clone(), holds: true, proof: Some(prove(kb, model, id)), why_not: None },
        None => Verdict { atom: atom.clone(), holds: false, proof: None, why_not: why_not(model, atom, 8) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_kernel_checked() {
        let kb = KnowledgeBase::load().unwrap();
        let r = ask(&kb, "implies_bb(owf, X)", &[], 200).unwrap();
        let targets: BTreeSet<String> = r.answers.iter().map(|a| a.bindings["X"].term.to_string()).collect();
        for t in ["prg", "prf", "prp", "signature", "commitment_sh", "zk_np", "mac", "ske"] {
            assert!(targets.contains(t), "owf should yield {t}");
        }
        assert!(!targets.contains("key_agreement"));
        assert!(r.answers.iter().all(|a| a.proofs.iter().all(|p| p.verified)));
    }

    #[test]
    fn separation_is_explained() {
        let kb = KnowledgeBase::load().unwrap();
        let r = ask(&kb, "bb_separated(owf, pke)", &[], 5).unwrap();
        assert_eq!(r.answers.len(), 1);
        let p = &r.answers[0].proofs[0];
        assert!(p.verified);
        // Several independent separation chains exist; Impagliazzo-Rudich must be among them.
        let all: Vec<&Proof> = std::iter::once(p).chain(p.alternatives.iter()).collect();
        assert!(all.len() >= 2);
        assert!(all.iter().all(|q| q.verified));
        assert!(all.iter().any(|q| q.citations.contains(&"IR89".to_string())));
        let r = ask(&kb, "implies_bb(owf, pke)", &[], 5).unwrap();
        assert!(r.answers.is_empty());
        assert_eq!(r.decision, Some(Decision::No));
        assert_eq!(r.around.unwrap().against[0].goal, p.goal);
    }

    /// What takes two things at once is listed with both of them.
    #[test]
    fn what_takes_several_things() {
        let kb = KnowledgeBase::load().unwrap();
        let labels = |query: &str| {
            let r = ask(&kb, query, &[], 500).unwrap();
            assert!(r.answers.iter().all(|a| a.proofs.iter().all(|p| p.verified)), "{query}");
            let label = |a: &Answer| a.bindings.values().map(|b| b.label.clone()).collect::<Vec<_>>().join(", ");
            r.answers.iter().map(label).collect::<Vec<_>>()
        };
        let has = |query: &str, label: &str| {
            let all = labels(query);
            assert!(all.iter().any(|l| l == label), "{query} should list {label}: {all:#?}");
        };
        has("implies(X, fhe)", "Leveled fully homomorphic encryption + Circular security");
        has(
            "implies(X, io), kind(X, assumption)",
            "Decision linear + Learning parity with noise + PRG in NC0 with polynomial stretch",
        );
        has("implies(io, X)", "Oblivious transfer, with one-way functions");
        // Whatever does it alone needs no other thing.
        assert!(!labels("implies(X, pke)").iter().any(|l| l.starts_with("Learning with errors + ")));
        // Nothing of the kind where one thing was asked about.
        let r = ask(&kb, "implies(owf, pke)", &[], 5).unwrap();
        assert!(r.answers.is_empty());
    }

    #[test]
    fn hypotheses_and_contradictions() {
        let kb = KnowledgeBase::load().unwrap();
        let r = ask(&kb, "subset(ph, X)", &["subset(np, bpp)".into(), "holds(lwe)".into()], 500).unwrap();
        assert!(r.answers.iter().any(|a| a.bindings["X"].term == Term::sym("bpp")));
        // LWE gives one-way functions, contradicting NP ⊆ BPP.
        assert!(!r.contradictions.is_empty());
        assert!(r.contradictions.iter().all(|p| p.verified && p.conditional));
    }
}
