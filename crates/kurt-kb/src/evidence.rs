//! What an answer rests on.
//!
//! A kernel-checked derivation is as good as the published results it starts
//! from. For each of them, and for each hypothesis, the knowledge base is
//! asked again as if it had never been stated: the answer either follows in
//! some other way or it hangs on that one result.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use kurt_kernel::{Certificate, Fact, Justification, Meta, Rule, Status, Term, Theory};
use kurt_logic::{EngineError, Limits, Model};
use serde::Serialize;

use crate::KnowledgeBase;
use crate::maps::render_fact;
use crate::reason::citations_of;

/// A publication the derivation uses.
#[derive(Clone, Debug, Serialize)]
pub struct ResultUse {
    pub key: String,
    pub citation: String,
    /// What it is used for.
    pub used_for: Vec<String>,
    /// Without it the answer cannot be derived any more.
    pub essential: bool,
    /// The publications another derivation rests on.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub instead: Vec<String>,
}

/// A hypothesis and whether the answer needs it.
#[derive(Clone, Debug, Serialize)]
pub struct HypothesisUse {
    pub atom: String,
    pub text: String,
    pub needed: bool,
}

/// A step that is not a theorem.
#[derive(Clone, Debug, Serialize)]
pub struct Unproven {
    pub text: String,
    pub status: Status,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Evidence {
    pub goal: String,
    pub text: String,
    /// The publications used, those the answer hangs on first.
    pub results: Vec<ResultUse>,
    pub hypotheses: Vec<HypothesisUse>,
    pub unproven: Vec<Unproven>,
}

/// Examines the answer `goal` under `hyps`; `None` when it does not hold.
pub fn evidence(kb: &KnowledgeBase, goal: &Term, hyps: &[Term]) -> Result<Option<Evidence>, EngineError> {
    let model = kb.model_with(hyps)?;
    let Some(cert) = model.certificate_for(goal) else { return Ok(None) };
    let relevant = Relevant::new(kb.theory(), goal);

    // Each question is a model of its own, so they can be asked side by side.
    let keys = citations_of(kb, &cert);
    let questions: Vec<Question<'_>> =
        keys.iter().map(|k| Question::Without(k)).chain(hyps.iter().map(Question::Dropping)).collect();
    let ask = |q: &Question<'_>| relevant.ask(goal, hyps, q);
    let workers = std::thread::available_parallelism().map_or(1, usize::from).min(8);
    let mut answers: Vec<Result<Option<Certificate>, EngineError>> = Vec::with_capacity(questions.len());
    for batch in questions.chunks(workers) {
        std::thread::scope(|s| {
            let running: Vec<_> = batch.iter().map(|q| s.spawn(|| ask(q))).collect();
            for (r, q) in running.into_iter().zip(batch) {
                // A worker that panicked is asked again here, where the panic is seen.
                answers.push(r.join().unwrap_or_else(|_| ask(q)));
            }
        });
    }
    let mut answers = answers.into_iter();

    let mut results = Vec::with_capacity(keys.len());
    for (key, other) in keys.iter().zip(answers.by_ref()) {
        let other = other?;
        results.push(ResultUse {
            key: key.clone(),
            citation: kb.reference(key).map_or_else(|| key.clone(), |r| r.citation()),
            used_for: used_for(kb, &cert, key),
            essential: other.is_none(),
            instead: other.map(|c| citations_of(kb, &c)).unwrap_or_default(),
        });
    }
    results.sort_by_key(|r| !r.essential);
    let mut hypotheses = Vec::with_capacity(hyps.len());
    for (h, other) in hyps.iter().zip(answers) {
        hypotheses.push(HypothesisUse { atom: h.pretty(), text: render_fact(kb, h), needed: other?.is_none() });
    }
    Ok(Some(Evidence {
        goal: goal.pretty(),
        text: render_fact(kb, goal),
        results,
        hypotheses,
        unproven: unproven(kb, &cert),
    }))
}

enum Question<'a> {
    /// The theory without what this publication is cited for.
    Without(&'a str),
    /// The hypotheses without this one.
    Dropping(&'a Term),
}

/// The part of the theory a goal can depend on: the predicates its own is
/// defined by, directly or not. Everything else cannot change the answer.
struct Relevant {
    facts: Vec<Fact>,
    rules: Vec<Rule>,
}

impl Relevant {
    fn new(theory: &Theory, goal: &Term) -> Relevant {
        let name = |t: &Term| t.functor().map(|(n, _)| n.to_string());
        let mut bodies: HashMap<String, Vec<String>> = HashMap::new();
        for r in theory.rules() {
            bodies.entry(name(&r.head).unwrap_or_default()).or_default().extend(r.body.iter().filter_map(name));
        }
        let mut seen: HashSet<String> = HashSet::new();
        let mut open: Vec<String> = name(goal).into_iter().collect();
        while let Some(p) = open.pop() {
            if seen.insert(p.clone()) {
                open.extend(bodies.get(&p).into_iter().flatten().cloned());
            }
        }
        let keep = |t: &Term| name(t).is_some_and(|n| seen.contains(&n));
        Relevant {
            facts: theory.facts().iter().filter(|f| keep(&f.atom)).cloned().collect(),
            rules: theory.rules().iter().filter(|r| keep(&r.head)).cloned().collect(),
        }
    }

    fn ask(&self, goal: &Term, hyps: &[Term], q: &Question<'_>) -> Result<Option<Certificate>, EngineError> {
        let cites = |m: &Meta| matches!(q, Question::Without(key) if m.cite.iter().any(|c| c == key));
        let facts = self.facts.iter().filter(|f| !cites(&f.meta)).cloned().collect();
        let rules = self.rules.iter().filter(|r| !cites(&r.meta)).cloned().collect();
        // A part of a valid theory is valid.
        let Ok(theory) = Theory::new(facts, rules) else { return Ok(None) };
        let rest: Vec<Term> = hyps.iter().filter(|h| !matches!(q, Question::Dropping(d) if d == h)).cloned().collect();
        let model = Model::saturate(Arc::new(theory), Limits::default())?.assume(&rest)?;
        Ok(model.certificate_for(goal))
    }
}

/// The clause behind each line of a certificate: its atom, and where it is from.
fn clauses<'a>(kb: &'a KnowledgeBase, cert: &'a Certificate) -> impl Iterator<Item = (&'a Term, &'a Meta)> {
    cert.lines.iter().filter_map(|l| {
        let meta = match &l.by {
            Justification::Axiom { fact } => kb.theory().fact(fact).map(|f| &f.meta),
            Justification::Rule { rule, .. } => kb.theory().rule(rule).map(|r| &r.meta),
            Justification::Hypothesis | Justification::Builtin => None,
        };
        meta.map(|m| (&l.atom, m))
    })
}

fn used_for(kb: &KnowledgeBase, cert: &Certificate, key: &str) -> Vec<String> {
    let mut seen = BTreeSet::new();
    clauses(kb, cert)
        .filter(|(_, m)| m.cite.iter().any(|c| c == key))
        .map(|(atom, _)| render_fact(kb, atom))
        .filter(|t| seen.insert(t.clone()))
        .collect()
}

fn unproven(kb: &KnowledgeBase, cert: &Certificate) -> Vec<Unproven> {
    let mut out: BTreeMap<String, Unproven> = BTreeMap::new();
    for (atom, m) in clauses(kb, cert) {
        if matches!(m.status, Status::Conjecture | Status::Assumption | Status::Heuristic) {
            let text = render_fact(kb, atom);
            out.entry(text.clone()).or_insert(Unproven { text, status: m.status, note: m.note.clone() });
        }
    }
    out.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SourceFile;

    fn kb(rules: &str) -> KnowledgeBase {
        KnowledgeBase::from_sources(vec![SourceFile { path: "t.kl".into(), text: rules.into() }]).unwrap()
    }

    fn atom(s: &str) -> Term {
        Term::parse(s).unwrap()
    }

    const TWO_WAYS: &str = r#"
        @id(a) @cite("A") implies(x, y).
        @id(b) @cite("B") implies(y, z).
        @id(c) @cite("C") implies(y, w).
        @id(d) @cite("D") implies(w, z).
        @id(g) @status(conjecture) @cite("G") implies(z, v).
        @id(trans) implies(P, R) :- implies(P, Q), implies(Q, R), neq(P, R).
        @id(mp) holds(Q) :- holds(P), implies(P, Q).
    "#;

    #[test]
    fn a_result_with_a_substitute_is_not_essential() {
        let kb = kb(TWO_WAYS);
        let e = evidence(&kb, &atom("implies(x, z)"), &[]).unwrap().unwrap();
        let seen: Vec<(&str, bool)> = e.results.iter().map(|r| (r.key.as_str(), r.essential)).collect();
        assert_eq!(seen, [("A", true), ("B", false)]);
        assert_eq!(e.results[1].instead, ["A", "C", "D"]);
        assert_eq!(e.results[1].used_for.len(), 1);
        assert!(e.unproven.is_empty() && e.hypotheses.is_empty());
    }

    #[test]
    fn hypotheses_are_dropped_one_by_one() {
        let kb = kb(TWO_WAYS);
        let hyps = [atom("holds(x)"), atom("holds(u)")];
        let e = evidence(&kb, &atom("holds(v)"), &hyps).unwrap().unwrap();
        assert_eq!(e.hypotheses.iter().map(|h| h.needed).collect::<Vec<_>>(), [true, false]);
        assert_eq!(e.unproven.len(), 1);
        assert_eq!(e.unproven[0].status, Status::Conjecture);
        // Either hypothesis alone is enough here, so neither is needed.
        let hyps = [atom("holds(x)"), atom("holds(y)")];
        let e = evidence(&kb, &atom("holds(z)"), &hyps).unwrap().unwrap();
        assert!(e.hypotheses.iter().all(|h| !h.needed));
        assert!(evidence(&kb, &atom("holds(z)"), &[]).unwrap().is_none());
    }

    #[test]
    fn the_real_knowledge_base() {
        let kb = KnowledgeBase::load().unwrap();
        // Impagliazzo and Rudich, or a chain through oblivious transfer.
        let e = evidence(&kb, &atom("bb_separated(owf, pke)"), &[]).unwrap().unwrap();
        assert!(!e.results.is_empty());
        assert!(e.results.iter().all(|r| !r.essential && !r.instead.is_empty()), "{:?}", e.results);
        // Rompel's theorem is the only way from one-way functions to signatures.
        let e = evidence(&kb, &atom("implies_bb(owf, signature)"), &[]).unwrap().unwrap();
        assert!(e.results[0].essential && e.results[0].key == "Rom90", "{:?}", e.results);
        assert!(e.results[0].citation.contains("Rompel"), "{}", e.results[0].citation);
    }
}
