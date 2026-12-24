//! Question answering with certificates.
//!
//! Every answer is accompanied by a certificate that has been re-checked by
//! the kernel before it is returned; an answer whose certificate fails the
//! check is reported as such rather than silently dropped.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use kurt_kernel::{Certificate, Checked, Justification, Term};
use kurt_logic::{Diagnostic, EngineError, FactId, Model, WhyNot, parse_query, why_not};
use serde::Serialize;

use crate::KnowledgeBase;
use crate::verdict::{Around, Decision, around};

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
    /// What is known around one that has no derivation.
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
    let answers: Vec<Answer> = raw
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
        () if !answers.is_empty() => (Some(Decision::Yes), None),
        () => around(kb, &model, &goals).map(|(d, a)| (Some(d), Some(a))).unwrap_or_default(),
    };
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
