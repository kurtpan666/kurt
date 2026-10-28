//! Semi-naive bottom-up evaluation with provenance.
//!
//! The engine saturates a theory (computes its least Herbrand model, bounded
//! by [`Limits`]) and remembers, for every derived atom, the first rule
//! instance that produced it. Because evaluation proceeds in rounds, the
//! recorded derivation of an atom is one of minimal height. Any derived atom
//! can then be turned into a [`Certificate`] for the kernel.
//!
//! Hypothetical reasoning ("suppose NP ⊆ BPP") is incremental: [`Model::assume`]
//! clones a saturated model, adds the hypotheses as a fresh delta and resumes
//! the fixpoint computation, so only consequences that involve a hypothesis are
//! recomputed.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use kurt_kernel::{Certificate, Justification, Line, Rule, Subst, Term, Theory, builtin};

pub type FactId = usize;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Premise {
    Fact(FactId),
    Builtin(Term),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Index into `theory.facts()`.
    Axiom(usize),
    Hypothesis,
    Rule {
        rule: usize,
        subst: Subst,
        premises: Vec<Premise>,
    },
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub atom: Term,
    pub origin: Origin,
    pub round: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_facts: usize,
    pub max_term_depth: usize,
    pub max_rounds: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { max_facts: 500_000, max_term_depth: 12, max_rounds: 10_000 }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EngineError {
    #[error("saturation exceeded {0} facts; the theory is probably generating unbounded terms")]
    TooManyFacts(usize),
    #[error("derived a term deeper than {0}: {1}")]
    TooDeep(usize, String),
    #[error("saturation did not converge within {0} rounds")]
    TooManyRounds(u32),
    #[error("hypothesis `{0}` must be a ground, non-built-in atom")]
    BadHypothesis(String),
}

/// One solution of a conjunctive query.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    /// Bindings of the query variables, in order of first occurrence.
    pub bindings: Vec<(Arc<str>, Term)>,
    /// The fact used for each non-built-in goal, in goal order.
    pub facts: Vec<FactId>,
}

#[derive(Clone, Debug)]
pub struct Model {
    theory: Arc<Theory>,
    limits: Limits,
    entries: Vec<Entry>,
    index: HashMap<Term, FactId>,
    by_pred: HashMap<(Arc<str>, usize), Vec<FactId>>,
    by_first: HashMap<(Arc<str>, Term), Vec<FactId>>,
    hypotheses: Vec<Term>,
    /// Round number of the most recent delta.
    round: u32,
}

/// Which slice of the model a body position may read during semi-naive
/// evaluation.
#[derive(Clone, Copy)]
enum Window {
    Old,
    Delta,
    All,
}

struct JoinCtx<'a> {
    rule_idx: usize,
    rule: &'a Rule,
    delta_pos: usize,
    delta: u32,
}

impl Model {
    /// Saturates `theory`.
    pub fn saturate(theory: Arc<Theory>, limits: Limits) -> Result<Model, EngineError> {
        let mut m = Model {
            theory: Arc::clone(&theory),
            limits,
            entries: Vec::new(),
            index: HashMap::new(),
            by_pred: HashMap::new(),
            by_first: HashMap::new(),
            hypotheses: Vec::new(),
            round: 0,
        };
        for (i, f) in theory.facts().iter().enumerate() {
            m.insert(f.atom.clone(), Origin::Axiom(i), 0);
        }
        m.run()?;
        Ok(m)
    }

    /// A new model extending `self` with `hyps`.
    pub fn assume(&self, hyps: &[Term]) -> Result<Model, EngineError> {
        let mut m = self.clone();
        let r = m.round + 1;
        let mut added = false;
        for h in hyps {
            let is_atom = matches!(h, Term::Sym(_) | Term::App(..));
            let is_builtin = h.functor().is_some_and(|(n, _)| builtin::arity(n).is_some());
            if !is_atom || !h.is_ground() || is_builtin {
                return Err(EngineError::BadHypothesis(h.to_string()));
            }
            if !m.hypotheses.contains(h) {
                m.hypotheses.push(h.clone());
            }
            if !m.index.contains_key(h) {
                m.insert(h.clone(), Origin::Hypothesis, r);
                added = true;
            }
        }
        if added {
            m.round = r;
            m.run()?;
        }
        Ok(m)
    }

    pub fn theory(&self) -> &Arc<Theory> {
        &self.theory
    }

    pub fn hypotheses(&self) -> &[Term] {
        &self.hypotheses
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn rounds(&self) -> u32 {
        self.round
    }

    pub fn entry(&self, id: FactId) -> &Entry {
        &self.entries[id]
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn lookup(&self, atom: &Term) -> Option<FactId> {
        self.index.get(atom).copied()
    }

    pub fn holds(&self, atom: &Term) -> bool {
        self.index.contains_key(atom)
    }

    /// All facts with the given predicate name and arity.
    pub fn facts_of(&self, pred: &str, arity: usize) -> impl Iterator<Item = &Term> + '_ {
        self.by_pred.get(&(Arc::from(pred), arity)).into_iter().flatten().map(|&id| &self.entries[id].atom)
    }

    /// Facts matching `pattern` (a possibly non-ground atom).
    pub fn matching(&self, pattern: &Term) -> Vec<FactId> {
        let Some((name, arity)) = pattern.functor() else {
            return Vec::new();
        };
        self.candidates(name, arity, pattern.args().first())
            .iter()
            .copied()
            .filter(|&id| pattern.match_ground(&self.entries[id].atom, &mut Subst::new()))
            .collect()
    }

    /// Facts whose predicate starts with `inconsistent` or is `contradiction`.
    pub fn contradictions(&self) -> Vec<FactId> {
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                e.atom.functor().is_some_and(|(n, _)| n == "contradiction" || n.starts_with("inconsistent"))
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// Does the derivation of `id` depend on any hypothesis?
    pub fn depends_on_hypotheses(&self, id: FactId) -> bool {
        let mut stack = vec![id];
        let mut seen = HashSet::new();
        while let Some(f) = stack.pop() {
            if !seen.insert(f) {
                continue;
            }
            match &self.entries[f].origin {
                Origin::Hypothesis => return true,
                Origin::Axiom(_) => {}
                Origin::Rule { premises, .. } => stack.extend(premises.iter().filter_map(|p| match p {
                    Premise::Fact(pf) => Some(*pf),
                    Premise::Builtin(_) => None,
                })),
            }
        }
        false
    }

    /// Solves a conjunctive query against the saturated model.
    pub fn query(&self, goals: &[Term], limit: usize) -> Vec<Answer> {
        let mut vars = Vec::new();
        for g in goals {
            g.collect_vars(&mut vars);
        }
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let mut facts = Vec::new();
        self.solve(goals, 0, &mut Subst::new(), &mut facts, &mut |s, facts| {
            let bindings: Vec<(Arc<str>, Term)> = vars
                .iter()
                .map(|v| (Arc::clone(v), s.get(v).cloned().unwrap_or_else(|| Term::Var(v.clone()))))
                .collect();
            if seen.insert(bindings.clone()) {
                out.push(Answer { bindings, facts: facts.to_vec() });
            }
            out.len() < limit
        });
        out
    }

    /// Depth-first join used by queries and explanations. The callback returns
    /// `false` to stop the search.
    fn solve(
        &self,
        goals: &[Term],
        i: usize,
        subst: &mut Subst,
        facts: &mut Vec<FactId>,
        emit: &mut dyn FnMut(&Subst, &[FactId]) -> bool,
    ) -> bool {
        if i == goals.len() {
            return emit(subst, facts);
        }
        let g = &goals[i];
        if let Some((name, _)) = g.functor()
            && builtin::arity(name).is_some()
        {
            if builtin::eval(&g.apply(subst)) == Some(true) {
                return self.solve(goals, i + 1, subst, facts, emit);
            }
            return true;
        }
        let Some((name, arity)) = g.functor() else {
            return true;
        };
        let first = g.args().first().map(|a| a.apply(subst));
        for &id in self.candidates(name, arity, first.as_ref()) {
            let mut s = subst.clone();
            if g.match_ground(&self.entries[id].atom, &mut s) {
                facts.push(id);
                let go_on = self.solve(goals, i + 1, &mut s, facts, emit);
                facts.pop();
                if !go_on {
                    return false;
                }
            }
        }
        true
    }

    fn candidates(&self, name: &str, arity: usize, first: Option<&Term>) -> &[FactId] {
        let key_name: Arc<str> = Arc::from(name);
        if let Some(first) = first.filter(|f| f.is_ground()) {
            return self.by_first.get(&(key_name, first.clone())).map(Vec::as_slice).unwrap_or(&[]);
        }
        self.by_pred.get(&(key_name, arity)).map(Vec::as_slice).unwrap_or(&[])
    }

    fn insert(&mut self, atom: Term, origin: Origin, round: u32) -> FactId {
        let id = self.entries.len();
        if let Some((name, arity)) = atom.functor() {
            let name: Arc<str> = Arc::from(name);
            self.by_pred.entry((Arc::clone(&name), arity)).or_default().push(id);
            if let Some(first) = atom.args().first() {
                self.by_first.entry((name, first.clone())).or_default().push(id);
            }
        }
        self.index.insert(atom.clone(), id);
        self.entries.push(Entry { atom, origin, round });
        id
    }

    fn run(&mut self) -> Result<(), EngineError> {
        let theory = Arc::clone(&self.theory);
        loop {
            if self.round > self.limits.max_rounds {
                return Err(EngineError::TooManyRounds(self.limits.max_rounds));
            }
            let delta = self.round;
            let mut fresh: Vec<(Term, Origin)> = Vec::new();
            let mut seen: HashSet<Term> = HashSet::new();
            for (ri, rule) in theory.rules().iter().enumerate() {
                for (pos, b) in rule.body.iter().enumerate() {
                    if b.functor().is_some_and(|(n, _)| builtin::arity(n).is_some()) {
                        continue;
                    }
                    let ctx = JoinCtx { rule_idx: ri, rule, delta_pos: pos, delta };
                    let mut premises = Vec::with_capacity(rule.body.len());
                    self.join(&ctx, 0, &mut Subst::new(), &mut premises, &mut fresh, &mut seen)?;
                }
            }
            if fresh.is_empty() {
                return Ok(());
            }
            self.round += 1;
            let r = self.round;
            for (atom, origin) in fresh {
                self.insert(atom, origin, r);
            }
            if self.entries.len() > self.limits.max_facts {
                return Err(EngineError::TooManyFacts(self.limits.max_facts));
            }
        }
    }

    fn join(
        &self,
        ctx: &JoinCtx<'_>,
        i: usize,
        subst: &mut Subst,
        premises: &mut Vec<Premise>,
        out: &mut Vec<(Term, Origin)>,
        seen: &mut HashSet<Term>,
    ) -> Result<(), EngineError> {
        let body = &ctx.rule.body;
        if i == body.len() {
            let head = ctx.rule.head.apply(subst);
            if head.depth() > self.limits.max_term_depth {
                return Err(EngineError::TooDeep(self.limits.max_term_depth, head.to_string()));
            }
            if !self.index.contains_key(&head) && seen.insert(head.clone()) {
                out.push((head, Origin::Rule { rule: ctx.rule_idx, subst: subst.clone(), premises: premises.clone() }));
            }
            return Ok(());
        }
        let atom = &body[i];
        let (name, arity) = atom.functor().unwrap_or(("", 0));
        if builtin::arity(name).is_some() {
            let g = atom.apply(subst);
            if builtin::eval(&g) == Some(true) {
                premises.push(Premise::Builtin(g));
                self.join(ctx, i + 1, subst, premises, out, seen)?;
                premises.pop();
            }
            return Ok(());
        }
        let window = match i.cmp(&ctx.delta_pos) {
            std::cmp::Ordering::Less => Window::Old,
            std::cmp::Ordering::Equal => Window::Delta,
            std::cmp::Ordering::Greater => Window::All,
        };
        let first = atom.args().first().map(|a| a.apply(subst));
        for &id in self.candidates(name, arity, first.as_ref()) {
            let e = &self.entries[id];
            let ok = match window {
                Window::Old => e.round < ctx.delta,
                Window::Delta => e.round == ctx.delta,
                Window::All => e.round <= ctx.delta,
            };
            if !ok {
                continue;
            }
            let mut s = subst.clone();
            if atom.match_ground(&e.atom, &mut s) {
                premises.push(Premise::Fact(id));
                self.join(ctx, i + 1, &mut s, premises, out, seen)?;
                premises.pop();
            }
        }
        Ok(())
    }

    /// Extracts a Hilbert-style certificate for fact `id`. Only the hypotheses
    /// actually used are listed.
    pub fn certificate(&self, id: FactId) -> Certificate {
        self.certificate_with(id, None)
    }

    /// Like [`Model::certificate`], with the origin of one fact replaced.
    fn certificate_with(&self, id: FactId, replace: Option<(FactId, &Origin)>) -> Certificate {
        let mut lines: Vec<Line> = Vec::new();
        let mut line_of: HashMap<FactId, usize> = HashMap::new();
        let mut builtin_line: HashMap<Term, usize> = HashMap::new();
        let mut hyps: BTreeSet<Term> = BTreeSet::new();
        let mut stack: Vec<(FactId, bool)> = vec![(id, false)];

        while let Some((f, expanded)) = stack.pop() {
            if line_of.contains_key(&f) {
                continue;
            }
            let entry = &self.entries[f];
            let origin = match replace {
                Some((rf, o)) if rf == f => o,
                _ => &entry.origin,
            };
            match origin {
                Origin::Axiom(i) => {
                    lines.push(Line {
                        atom: entry.atom.clone(),
                        by: Justification::Axiom { fact: self.theory.facts()[*i].id.clone() },
                    });
                    line_of.insert(f, lines.len() - 1);
                }
                Origin::Hypothesis => {
                    hyps.insert(entry.atom.clone());
                    lines.push(Line { atom: entry.atom.clone(), by: Justification::Hypothesis });
                    line_of.insert(f, lines.len() - 1);
                }
                Origin::Rule { rule, subst, premises } => {
                    if !expanded {
                        stack.push((f, true));
                        for p in premises.iter().rev() {
                            if let Premise::Fact(pf) = p
                                && !line_of.contains_key(pf)
                            {
                                stack.push((*pf, false));
                            }
                        }
                        continue;
                    }
                    let mut from = Vec::with_capacity(premises.len());
                    for p in premises {
                        match p {
                            Premise::Fact(pf) => from.push(line_of[pf]),
                            Premise::Builtin(t) => {
                                let n = *builtin_line.entry(t.clone()).or_insert_with(|| {
                                    lines.push(Line { atom: t.clone(), by: Justification::Builtin });
                                    lines.len() - 1
                                });
                                from.push(n);
                            }
                        }
                    }
                    let rule = &self.theory.rules()[*rule];
                    lines.push(Line {
                        atom: entry.atom.clone(),
                        by: Justification::Rule {
                            rule: rule.id.clone(),
                            subst: subst.iter().map(|(k, v)| (k.to_string(), v.clone())).collect(),
                            from,
                        },
                    });
                    line_of.insert(f, lines.len() - 1);
                }
            }
        }
        Certificate::new(&self.theory, hyps.into_iter().collect(), lines)
    }

    pub fn certificate_for(&self, atom: &Term) -> Option<Certificate> {
        self.lookup(atom).map(|id| self.certificate(id))
    }

    /// Alternative derivations of fact `id`: other rule instances whose head
    /// is the fact and whose premises were all derived no later than the
    /// fact itself (so none of them depends on it). Returns up to `limit`
    /// certificates, starting with the recorded one.
    pub fn alternative_certificates(&self, id: FactId, limit: usize) -> Vec<Certificate> {
        let mut out = vec![self.certificate(id)];
        let entry = &self.entries[id];
        let round = entry.round;
        let mut seen: HashSet<(usize, Vec<Premise>)> = HashSet::new();
        if let Origin::Rule { rule, premises, .. } = &entry.origin {
            seen.insert((*rule, premises.clone()));
        }
        for (ri, rule) in self.theory.rules().iter().enumerate() {
            if out.len() >= limit {
                break;
            }
            let mut s = Subst::new();
            if !rule.head.match_ground(&entry.atom, &mut s) {
                continue;
            }
            let mut found: Vec<(Subst, Vec<Premise>)> = Vec::new();
            self.instances(&rule.body, 0, &mut s, &mut Vec::new(), round, id, &mut found, limit * 4);
            for (subst, premises) in found {
                if out.len() >= limit {
                    break;
                }
                if !seen.insert((ri, premises.clone())) {
                    continue;
                }
                let origin = Origin::Rule { rule: ri, subst, premises };
                out.push(self.certificate_with(id, Some((id, &origin))));
            }
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn instances(
        &self,
        body: &[Term],
        i: usize,
        subst: &mut Subst,
        premises: &mut Vec<Premise>,
        max_round: u32,
        exclude: FactId,
        out: &mut Vec<(Subst, Vec<Premise>)>,
        cap: usize,
    ) {
        if out.len() >= cap {
            return;
        }
        if i == body.len() {
            out.push((subst.clone(), premises.clone()));
            return;
        }
        let atom = &body[i];
        let (name, arity) = atom.functor().unwrap_or(("", 0));
        if builtin::arity(name).is_some() {
            let g = atom.apply(subst);
            if builtin::eval(&g) == Some(true) {
                premises.push(Premise::Builtin(g));
                self.instances(body, i + 1, subst, premises, max_round, exclude, out, cap);
                premises.pop();
            }
            return;
        }
        let first = atom.args().first().map(|a| a.apply(subst));
        for &fid in self.candidates(name, arity, first.as_ref()) {
            let e = &self.entries[fid];
            if fid == exclude || e.round > max_round {
                continue;
            }
            let mut s = subst.clone();
            if atom.match_ground(&e.atom, &mut s) {
                premises.push(Premise::Fact(fid));
                self.instances(body, i + 1, &mut s, premises, max_round, exclude, out, cap);
                premises.pop();
            }
        }
    }

    /// The facts of the theory and the rules used to derive `id`, for display.
    pub fn support(&self, id: FactId) -> (BTreeSet<String>, BTreeSet<String>) {
        let cert = self.certificate(id);
        let mut facts = BTreeSet::new();
        let mut rules = BTreeSet::new();
        for l in &cert.lines {
            match &l.by {
                Justification::Axiom { fact } => {
                    facts.insert(fact.clone());
                }
                Justification::Rule { rule, .. } => {
                    rules.insert(rule.clone());
                }
                _ => {}
            }
        }
        (facts, rules)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax::Program;
    use kurt_kernel::check;

    fn model(src: &str) -> Model {
        let mut p = Program::default();
        p.add_file("t.kl", src).unwrap();
        Model::saturate(Arc::new(p.into_theory().unwrap()), Limits::default()).unwrap()
    }

    const MINI: &str = r#"
        @id(hill) implies(owf, prg).
        @id(ggm) implies(prg, prf).
        @id(lr) implies(prf, prp).
        implies(prf, mac).
        @id(trans) implies(A, C) :- implies(A, B), implies(B, C), neq(A, C).
        @id(mp) holds(Y) :- holds(X), implies(X, Y).
        @id(mt) fails(X) :- fails(Y), implies(X, Y).
        @id(clash) inconsistent(X) :- holds(X), fails(X).
    "#;

    fn t(s: &str) -> Term {
        Term::parse(s).unwrap()
    }

    #[test]
    fn transitive_closure_and_certificates() {
        let m = model(MINI);
        assert!(m.holds(&t("implies(owf, prp)")));
        assert!(m.holds(&t("implies(owf, mac)")));
        assert!(!m.holds(&t("implies(prf, owf)")));
        let cert = m.certificate_for(&t("implies(owf, prp)")).unwrap();
        let ok = check(m.theory(), &cert).unwrap();
        assert!(ok.unconditional());
        assert_eq!(ok.axioms.len(), 3);
    }

    #[test]
    fn hypothetical_reasoning_is_incremental_and_checked() {
        let base = model(MINI);
        let before = base.len();
        let m = base.assume(&[t("holds(owf)"), t("fails(prp)")]).unwrap();
        assert_eq!(base.len(), before, "base model must be untouched");
        assert!(m.holds(&t("holds(mac)")));
        assert!(m.holds(&t("fails(owf)")));
        // owf, prg, prf and prp are all both derived to hold and to fail.
        let clash = m.contradictions();
        assert_eq!(clash.len(), 4);
        let owf = m.lookup(&t("inconsistent(owf)")).unwrap();
        assert!(clash.contains(&owf));
        let cert = m.certificate(owf);
        let ok = check(m.theory(), &cert).unwrap();
        assert_eq!(ok.hypotheses.len(), 2);
        assert!(m.depends_on_hypotheses(owf));
        assert!(!m.depends_on_hypotheses(m.lookup(&t("implies(owf, prf)")).unwrap()));
    }

    #[test]
    fn queries() {
        let m = model(MINI);
        let ans = m.query(&[t("implies(owf, X)")], 100);
        let xs: BTreeSet<String> = ans.iter().map(|a| a.bindings[0].1.to_string()).collect();
        assert_eq!(xs, ["mac", "prf", "prg", "prp"].iter().map(|s| s.to_string()).collect());
        let ans = m.query(&[t("implies(X, prf)"), t("implies(owf, X)")], 100);
        assert_eq!(ans.len(), 1);
        assert_eq!(ans[0].bindings[0].1, t("prg"));
        assert_eq!(m.query(&[t("implies(owf, X)")], 2).len(), 2);
    }

    #[test]
    fn runaway_generation_is_bounded() {
        let mut p = Program::default();
        p.add_file("t.kl", "nat(z).\n@id(s) nat(s(X)) :- nat(X).").unwrap();
        let th = Arc::new(p.into_theory().unwrap());
        let err = Model::saturate(th, Limits::default()).unwrap_err();
        assert!(matches!(err, EngineError::TooDeep(..)));
    }

    #[test]
    fn alternative_derivations_are_valid() {
        let m = model(
            r#"
            implies(a, b). implies(b, d). implies(a, c). implies(c, d).
            @id(trans) implies(A, C) :- implies(A, B), implies(B, C), neq(A, C).
        "#,
        );
        let id = m.lookup(&t("implies(a, d)")).unwrap();
        let alts = m.alternative_certificates(id, 5);
        assert_eq!(alts.len(), 2);
        for c in &alts {
            check(m.theory(), c).unwrap();
        }
        assert_ne!(alts[0], alts[1]);
    }

    #[test]
    fn rejects_bad_hypotheses() {
        let m = model(MINI);
        assert!(m.assume(&[t("holds(X)")]).is_err());
        assert!(m.assume(&[t("neq(a, b)")]).is_err());
    }
}
