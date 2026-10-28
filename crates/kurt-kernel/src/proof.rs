//! Certificates and the proof checker.
//!
//! A certificate is a Hilbert-style derivation: a finite sequence of ground
//! atoms, each of which is an axiom of the theory, one of the declared
//! hypotheses, a true built-in, or the conclusion of a rule instance whose
//! premises are earlier lines. This is exactly the notion of proof that Gödel
//! arithmetised in 1931, and the SHA-256 digest of a certificate plays the role
//! of its Gödel number.
//!
//! The checker below is the only code that has to be trusted. It does no
//! search: it only compares terms produced by applying the stated
//! substitutions.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::builtin;
use crate::term::{Subst, Term};
use crate::theory::{Theory, sha256_tagged};

pub const CERT_FORMAT: &str = "kurt-cert/1";
const MAX_LINES: usize = 1_000_000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "by", rename_all = "lowercase")]
pub enum Justification {
    /// The line is the fact with this id.
    Axiom { fact: String },
    /// The line is one of the certificate's hypotheses.
    Hypothesis,
    /// The line is a built-in atom that evaluates to true.
    Builtin,
    /// The line is the head of `rule` under `subst`; `from[i]` is the line
    /// that discharges the `i`-th body atom.
    Rule { rule: String, subst: BTreeMap<String, Term>, from: Vec<usize> },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub atom: Term,
    #[serde(flatten)]
    pub by: Justification,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Certificate {
    pub format: String,
    /// Digest of the theory the derivation lives in.
    pub theory: String,
    #[serde(default)]
    pub hypotheses: Vec<Term>,
    pub lines: Vec<Line>,
    pub goal: Term,
}

/// What a successful check establishes, and from what.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Checked {
    pub goal: Term,
    pub digest: String,
    pub lines: usize,
    pub depth: usize,
    pub axioms: BTreeSet<String>,
    pub rules: BTreeSet<String>,
    pub hypotheses: BTreeSet<Term>,
}

impl Checked {
    /// True when the goal was derived from the theory alone.
    pub fn unconditional(&self) -> bool {
        self.hypotheses.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CheckError {
    #[error("unsupported certificate format `{0}`")]
    Format(String),
    #[error("certificate is for theory {found}, but the kernel holds {expected}")]
    TheoryMismatch { expected: String, found: String },
    #[error("certificate has no lines")]
    Empty,
    #[error("certificate has more than {MAX_LINES} lines")]
    TooLarge,
    #[error("the last line does not state the goal")]
    GoalMismatch,
    #[error("hypothesis `{0}` is not a ground, non-built-in atom")]
    BadHypothesis(String),
    #[error("line {0}: not a ground atom")]
    NotGroundAtom(usize),
    #[error("line {0}: unknown fact `{1}`")]
    UnknownFact(usize, String),
    #[error("line {0}: atom differs from fact `{1}`")]
    FactMismatch(usize, String),
    #[error("line {0}: not among the declared hypotheses")]
    NotAHypothesis(usize),
    #[error("line {0}: built-in does not evaluate to true")]
    BuiltinFalse(usize),
    #[error("line {0}: unknown rule `{1}`")]
    UnknownRule(usize, String),
    #[error("line {0}: bad substitution ({1})")]
    BadSubst(usize, String),
    #[error("line {0}: rule head under the substitution is not the line's atom")]
    HeadMismatch(usize),
    #[error("line {0}: rule has {1} body atoms but {2} premises were given")]
    PremiseCount(usize, usize, usize),
    #[error("line {0}: premise {1} does not refer to an earlier line")]
    ForwardReference(usize, usize),
    #[error("line {0}: premise {1} does not match body atom {2}")]
    PremiseMismatch(usize, usize, usize),
}

impl Certificate {
    pub fn new(theory: &Theory, hypotheses: Vec<Term>, lines: Vec<Line>) -> Certificate {
        let goal = lines.last().map(|l| l.atom.clone()).unwrap_or_else(|| Term::sym("empty"));
        Certificate { format: CERT_FORMAT.to_string(), theory: theory.digest().to_string(), hypotheses, lines, goal }
    }

    /// The certificate's "Gödel number": a digest of its canonical JSON.
    pub fn digest(&self) -> String {
        let bytes = serde_json::to_vec(self).unwrap_or_default();
        sha256_tagged(&bytes)
    }

    /// Renders the derivation as numbered lines, one justification per line.
    pub fn render_text(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "theory {}", self.theory);
        if !self.hypotheses.is_empty() {
            let hyps: Vec<String> = self.hypotheses.iter().map(Term::pretty).collect();
            let _ = writeln!(out, "assume {}", hyps.join("; "));
        }
        let width = self.lines.iter().map(|l| l.atom.pretty().len()).max().unwrap_or(0).min(60);
        for (n, line) in self.lines.iter().enumerate() {
            let why = match &line.by {
                Justification::Axiom { fact } => format!("axiom {fact}"),
                Justification::Hypothesis => "hypothesis".to_string(),
                Justification::Builtin => "built-in".to_string(),
                Justification::Rule { rule, from, .. } => {
                    let from: Vec<String> = from.iter().map(usize::to_string).collect();
                    format!("{rule} from {}", from.join(", "))
                }
            };
            let _ = writeln!(out, "{n:>4}. {:<width$}  {why}", line.atom.pretty());
        }
        let _ = writeln!(out, "  QED {}", self.goal.pretty());
        out
    }
}

/// Checks `cert` against `theory`. This is the trusted kernel.
pub fn check(theory: &Theory, cert: &Certificate) -> Result<Checked, CheckError> {
    if cert.format != CERT_FORMAT {
        return Err(CheckError::Format(cert.format.clone()));
    }
    if cert.theory != theory.digest() {
        return Err(CheckError::TheoryMismatch { expected: theory.digest().to_string(), found: cert.theory.clone() });
    }
    if cert.lines.is_empty() {
        return Err(CheckError::Empty);
    }
    if cert.lines.len() > MAX_LINES {
        return Err(CheckError::TooLarge);
    }
    for h in &cert.hypotheses {
        let is_atom = matches!(h, Term::Sym(_) | Term::App(..));
        let is_builtin = h.functor().is_some_and(|(n, _)| builtin::arity(n).is_some());
        if !is_atom || !h.is_ground() || is_builtin {
            return Err(CheckError::BadHypothesis(h.to_string()));
        }
    }

    let mut depth = vec![0usize; cert.lines.len()];
    let mut axioms = BTreeSet::new();
    let mut rules = BTreeSet::new();
    let mut hyps_used = BTreeSet::new();

    for (n, line) in cert.lines.iter().enumerate() {
        if !matches!(line.atom, Term::Sym(_) | Term::App(..)) || !line.atom.is_ground() {
            return Err(CheckError::NotGroundAtom(n));
        }
        match &line.by {
            Justification::Axiom { fact } => {
                let f = theory.fact(fact).ok_or_else(|| CheckError::UnknownFact(n, fact.clone()))?;
                if f.atom != line.atom {
                    return Err(CheckError::FactMismatch(n, fact.clone()));
                }
                axioms.insert(fact.clone());
                depth[n] = 1;
            }
            Justification::Hypothesis => {
                if !cert.hypotheses.contains(&line.atom) {
                    return Err(CheckError::NotAHypothesis(n));
                }
                hyps_used.insert(line.atom.clone());
                depth[n] = 1;
            }
            Justification::Builtin => {
                if builtin::eval(&line.atom) != Some(true) {
                    return Err(CheckError::BuiltinFalse(n));
                }
                depth[n] = 1;
            }
            Justification::Rule { rule: rule_id, subst, from } => {
                let rule = theory.rule(rule_id).ok_or_else(|| CheckError::UnknownRule(n, rule_id.clone()))?;
                let vars = rule.vars();
                if vars.len() != subst.len() {
                    return Err(CheckError::BadSubst(
                        n,
                        format!("rule has {} variables, {} bound", vars.len(), subst.len()),
                    ));
                }
                let mut s = Subst::new();
                for v in &vars {
                    let Some(value) = subst.get(v.as_ref()) else {
                        return Err(CheckError::BadSubst(n, format!("`{v}` is unbound")));
                    };
                    if !value.is_ground() {
                        return Err(CheckError::BadSubst(n, format!("`{v}` is not ground")));
                    }
                    s.insert(Arc::clone(v), value.clone());
                }
                if rule.head.apply(&s) != line.atom {
                    return Err(CheckError::HeadMismatch(n));
                }
                if from.len() != rule.body.len() {
                    return Err(CheckError::PremiseCount(n, rule.body.len(), from.len()));
                }
                let mut d = 0;
                for (i, (&p, body_atom)) in from.iter().zip(&rule.body).enumerate() {
                    if p >= n {
                        return Err(CheckError::ForwardReference(n, p));
                    }
                    if body_atom.apply(&s) != cert.lines[p].atom {
                        return Err(CheckError::PremiseMismatch(n, p, i));
                    }
                    d = d.max(depth[p]);
                }
                rules.insert(rule_id.clone());
                depth[n] = d + 1;
            }
        }
    }

    let last = cert.lines.len() - 1;
    if cert.lines[last].atom != cert.goal {
        return Err(CheckError::GoalMismatch);
    }
    Ok(Checked {
        goal: cert.goal.clone(),
        digest: cert.digest(),
        lines: cert.lines.len(),
        depth: depth[last],
        axioms,
        rules,
        hypotheses: hyps_used,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theory::{Fact, Meta, Rule};

    fn t(s: &str) -> Term {
        Term::parse(s).unwrap()
    }

    fn theory() -> Theory {
        let fact = |id: &str, a: &str| Fact { id: id.into(), atom: t(a), meta: Meta::default() };
        Theory::new(
            vec![fact("hill99", "implies(owf, prg)"), fact("ggm86", "implies(prg, prf)")],
            vec![
                Rule {
                    id: "trans".into(),
                    head: t("implies(A, C)"),
                    body: vec![t("implies(A, B)"), t("implies(B, C)"), t("neq(A, C)")],
                    meta: Meta::default(),
                },
                Rule {
                    id: "mp".into(),
                    head: t("holds(Y)"),
                    body: vec![t("holds(X)"), t("implies(X, Y)")],
                    meta: Meta::default(),
                },
            ],
        )
        .unwrap()
    }

    fn subst(pairs: &[(&str, &str)]) -> BTreeMap<String, Term> {
        pairs.iter().map(|(k, v)| (k.to_string(), t(v))).collect()
    }

    fn good_cert(th: &Theory) -> Certificate {
        Certificate::new(
            th,
            vec![t("holds(owf)")],
            vec![
                Line { atom: t("implies(owf, prg)"), by: Justification::Axiom { fact: "hill99".into() } },
                Line { atom: t("implies(prg, prf)"), by: Justification::Axiom { fact: "ggm86".into() } },
                Line { atom: t("neq(owf, prf)"), by: Justification::Builtin },
                Line {
                    atom: t("implies(owf, prf)"),
                    by: Justification::Rule {
                        rule: "trans".into(),
                        subst: subst(&[("A", "owf"), ("B", "prg"), ("C", "prf")]),
                        from: vec![0, 1, 2],
                    },
                },
                Line { atom: t("holds(owf)"), by: Justification::Hypothesis },
                Line {
                    atom: t("holds(prf)"),
                    by: Justification::Rule {
                        rule: "mp".into(),
                        subst: subst(&[("X", "owf"), ("Y", "prf")]),
                        from: vec![4, 3],
                    },
                },
            ],
        )
    }

    #[test]
    fn accepts_valid_derivation() {
        let th = theory();
        let cert = good_cert(&th);
        let ok = check(&th, &cert).unwrap();
        assert_eq!(ok.goal, t("holds(prf)"));
        assert_eq!(ok.depth, 3);
        assert!(!ok.unconditional());
        assert_eq!(ok.axioms.len(), 2);
        assert!(cert.render_text().contains("QED holds(prf)"));
    }

    #[test]
    fn json_roundtrip_preserves_digest() {
        let th = theory();
        let cert = good_cert(&th);
        let json = serde_json::to_string_pretty(&cert).unwrap();
        assert!(json.contains("\"by\": \"hypothesis\""));
        let back: Certificate = serde_json::from_str(&json).unwrap();
        assert_eq!(back, cert);
        assert_eq!(back.digest(), cert.digest());
        assert!(check(&th, &back).is_ok());
    }

    #[test]
    fn rejects_tampering() {
        let th = theory();

        let mut c = good_cert(&th);
        c.lines[3].atom = t("implies(owf, owf)");
        assert!(check(&th, &c).is_err());

        let mut c = good_cert(&th);
        c.hypotheses.clear();
        assert_eq!(check(&th, &c), Err(CheckError::NotAHypothesis(4)));

        let mut c = good_cert(&th);
        if let Justification::Rule { from, .. } = &mut c.lines[5].by {
            from[0] = 5;
        }
        assert_eq!(check(&th, &c), Err(CheckError::ForwardReference(5, 5)));

        let mut c = good_cert(&th);
        c.lines[2].atom = t("neq(owf, owf)");
        assert_eq!(check(&th, &c), Err(CheckError::BuiltinFalse(2)));

        let mut c = good_cert(&th);
        if let Justification::Rule { subst, .. } = &mut c.lines[3].by {
            subst.insert("Z".into(), t("junk"));
        }
        assert!(matches!(check(&th, &c), Err(CheckError::BadSubst(3, _))));

        let mut c = good_cert(&th);
        c.goal = t("holds(prg)");
        assert_eq!(check(&th, &c), Err(CheckError::GoalMismatch));

        let mut c = good_cert(&th);
        c.theory = "sha256:00".into();
        assert!(matches!(check(&th, &c), Err(CheckError::TheoryMismatch { .. })));
    }
}
