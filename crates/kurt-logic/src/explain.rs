//! "Why not?" explanations in the style of classic expert systems.
//!
//! When a goal is not derivable, the engine reports, for every rule whose head
//! matches the goal, how far the rule body could be satisfied and which atom
//! blocked it. Together with near misses (facts that share the goal's
//! predicate and one of its arguments) this usually points straight at the
//! missing link, or at the separation result that rules the link out.

use kurt_kernel::{Subst, Term, builtin};
use serde::Serialize;

use crate::engine::Model;

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Attempt {
    pub rule: String,
    /// The rule's head instantiated by matching it against the goal.
    pub head: Term,
    /// Body atoms that could be satisfied, instantiated.
    pub satisfied: Vec<Term>,
    /// The first body atom that could not be satisfied, instantiated as far as
    /// the best partial match allows.
    pub blocked_at: Term,
    pub progress: usize,
    pub body_len: usize,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct WhyNot {
    pub goal: Term,
    pub attempts: Vec<Attempt>,
    pub near_misses: Vec<Term>,
}

const SEARCH_BUDGET: usize = 20_000;

/// Explains why the ground atom `goal` is not in `model`. Returns `None` if the
/// goal is in fact derivable or is not ground.
pub fn why_not(model: &Model, goal: &Term, limit: usize) -> Option<WhyNot> {
    if model.holds(goal) || !goal.is_ground() {
        return None;
    }
    let mut attempts = Vec::new();
    for rule in model.theory().rules() {
        let mut s = Subst::new();
        if !rule.head.match_ground(goal, &mut s) {
            continue;
        }
        let mut best: Option<(usize, Subst)> = None;
        let mut budget = SEARCH_BUDGET;
        deepest(model, &rule.body, 0, &mut s, &mut best, &mut budget);
        let (progress, subst) = best.unwrap_or((0, s));
        attempts.push(Attempt {
            rule: rule.id.clone(),
            head: rule.head.apply(&subst),
            satisfied: rule.body[..progress].iter().map(|b| b.apply(&subst)).collect(),
            blocked_at: rule.body[progress.min(rule.body.len() - 1)].apply(&subst),
            progress,
            body_len: rule.body.len(),
        });
    }
    attempts.sort_by(|a, b| {
        let fa = a.progress as f64 / a.body_len as f64;
        let fb = b.progress as f64 / b.body_len as f64;
        fb.total_cmp(&fa).then(b.progress.cmp(&a.progress))
    });
    attempts.truncate(limit);
    Some(WhyNot { goal: goal.clone(), attempts, near_misses: near_misses(model, goal, limit) })
}

/// Explores the body depth-first and records the longest satisfiable prefix.
fn deepest(
    model: &Model,
    body: &[Term],
    i: usize,
    subst: &mut Subst,
    best: &mut Option<(usize, Subst)>,
    budget: &mut usize,
) {
    if *budget == 0 {
        return;
    }
    *budget -= 1;
    if best.as_ref().is_none_or(|(p, _)| i > *p) {
        *best = Some((i, subst.clone()));
    }
    if i == body.len() {
        return;
    }
    let atom = &body[i];
    if atom.functor().is_some_and(|(n, _)| builtin::arity(n).is_some()) {
        if builtin::eval(&atom.apply(subst)) == Some(true) {
            deepest(model, body, i + 1, subst, best, budget);
        }
        return;
    }
    for id in model.matching(&atom.apply(subst)) {
        let mut s = subst.clone();
        if atom.match_ground(&model.entry(id).atom, &mut s) {
            deepest(model, body, i + 1, &mut s, best, budget);
            if *budget == 0 {
                return;
            }
        }
    }
}

/// Facts with the goal's predicate that agree with it in at least one
/// argument position.
fn near_misses(model: &Model, goal: &Term, limit: usize) -> Vec<Term> {
    let Some((name, arity)) = goal.functor() else {
        return Vec::new();
    };
    let args = goal.args();
    let mut out: Vec<Term> =
        model.facts_of(name, arity).filter(|f| f.args().iter().zip(args).any(|(a, b)| a == b)).cloned().collect();
    out.sort();
    out.truncate(limit);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Limits;
    use crate::syntax::Program;
    use std::sync::Arc;

    #[test]
    fn explains_missing_links() {
        let mut p = Program::default();
        p.add_file(
            "t.kl",
            r#"
            implies(owf, prg). implies(prg, prf). implies(tdp, pke).
            @id(trans) implies(A, C) :- implies(A, B), implies(B, C), neq(A, C).
        "#,
        )
        .unwrap();
        let m = Model::saturate(Arc::new(p.into_theory().unwrap()), Limits::default()).unwrap();
        let goal = Term::parse("implies(owf, pke)").unwrap();
        let w = why_not(&m, &goal, 5).unwrap();
        assert_eq!(w.attempts[0].rule, "trans");
        assert_eq!(w.attempts[0].progress, 1);
        assert_eq!(w.attempts[0].blocked_at.args()[1], Term::sym("pke"));
        assert!(w.near_misses.contains(&Term::parse("implies(owf, prf)").unwrap()));
        assert!(w.near_misses.contains(&Term::parse("implies(tdp, pke)").unwrap()));
        assert!(why_not(&m, &Term::parse("implies(owf, prf)").unwrap(), 5).is_none());
    }
}
