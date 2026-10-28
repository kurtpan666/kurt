//! Theories: named ground facts (axioms) and Horn rules, plus their digest.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::builtin;
use crate::term::Term;

/// Epistemic status of a fact or rule. It never affects checking; it is
/// reported so that a reader can tell a theorem from a conjecture at a glance.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// A published, refereed theorem.
    #[default]
    Theorem,
    /// Well known and easy, usually without a canonical reference.
    Folklore,
    /// Widely believed but unproven.
    Conjecture,
    /// A hardness assumption taken as an axiom.
    Assumption,
    /// True by definition.
    Definition,
    /// A heuristic or methodological principle (e.g. "the ROM is not
    /// instantiable in general"), used for advice rather than for proofs.
    Heuristic,
    /// A known proof barrier.
    Barrier,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Theorem => "theorem",
            Status::Folklore => "folklore",
            Status::Conjecture => "conjecture",
            Status::Assumption => "assumption",
            Status::Definition => "definition",
            Status::Heuristic => "heuristic",
            Status::Barrier => "barrier",
        }
    }
}

/// Bibliographic and provenance metadata. Excluded from the digest, so fixing
/// a citation does not invalidate existing certificates.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Meta {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cite: Vec<String>,
    #[serde(default)]
    pub status: Status,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Where the clause was written, e.g. `kb/rules/minicrypt.kl:12`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fact {
    pub id: String,
    pub atom: Term,
    pub meta: Meta,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    pub id: String,
    pub head: Term,
    pub body: Vec<Term>,
    pub meta: Meta,
}

impl Rule {
    /// Variables in order of first occurrence (head first, then body). This
    /// order is also used when rules are exported as universally quantified
    /// axioms to other proof assistants.
    pub fn vars(&self) -> Vec<Arc<str>> {
        let mut out = Vec::new();
        self.head.collect_vars(&mut out);
        for b in &self.body {
            b.collect_vars(&mut out);
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TheoryError {
    #[error("duplicate clause id `{0}`")]
    DuplicateId(String),
    #[error("fact `{0}` is not a ground atom")]
    NonGroundFact(String),
    #[error("clause `{0}`: `{1}` is not an atom")]
    NotAnAtom(String, String),
    #[error("clause `{0}` redefines built-in predicate `{1}`")]
    BuiltinRedefined(String, String),
    #[error("rule `{0}` has an empty body")]
    EmptyBody(String),
    #[error("rule `{0}` is unsafe: head variable `{1}` does not occur in a body atom")]
    UnsafeHead(String, String),
    #[error("rule `{0}`: variable `{1}` of built-in `{2}` is not bound by an earlier body atom")]
    UnboundBuiltin(String, String, String),
    #[error("clause `{0}`: built-in `{1}` has the wrong arity")]
    BuiltinArity(String, String),
    #[error("predicate `{0}` is used with arities {1} and {2} (first seen in `{3}`, again in `{4}`)")]
    ArityMismatch(String, usize, usize, String, String),
}

/// An immutable, validated theory.
#[derive(Debug, Clone)]
pub struct Theory {
    facts: Vec<Fact>,
    rules: Vec<Rule>,
    fact_by_id: HashMap<String, usize>,
    rule_by_id: HashMap<String, usize>,
    digest: String,
}

pub const THEORY_FORMAT: &str = "kurt-theory/1";

impl Theory {
    pub fn new(facts: Vec<Fact>, rules: Vec<Rule>) -> Result<Theory, TheoryError> {
        let mut fact_by_id = HashMap::new();
        let mut rule_by_id = HashMap::new();
        let mut arities: HashMap<String, (usize, String)> = HashMap::new();

        let mut note_arity = |atom: &Term, clause: &str| -> Result<(), TheoryError> {
            if let Some((name, arity)) = atom.functor() {
                match arities.get(name) {
                    Some((a, first)) if *a != arity => {
                        return Err(TheoryError::ArityMismatch(
                            name.to_string(),
                            *a,
                            arity,
                            first.clone(),
                            clause.to_string(),
                        ));
                    }
                    Some(_) => {}
                    None => {
                        arities.insert(name.to_string(), (arity, clause.to_string()));
                    }
                }
            }
            Ok(())
        };

        for (i, f) in facts.iter().enumerate() {
            if fact_by_id.insert(f.id.clone(), i).is_some() {
                return Err(TheoryError::DuplicateId(f.id.clone()));
            }
            check_atom(&f.id, &f.atom)?;
            if !f.atom.is_ground() {
                return Err(TheoryError::NonGroundFact(f.id.clone()));
            }
            if is_builtin_atom(&f.atom) {
                return Err(builtin_redefined(&f.id, &f.atom));
            }
            note_arity(&f.atom, &f.id)?;
        }

        for (i, r) in rules.iter().enumerate() {
            if fact_by_id.contains_key(&r.id) || rule_by_id.insert(r.id.clone(), i).is_some() {
                return Err(TheoryError::DuplicateId(r.id.clone()));
            }
            check_atom(&r.id, &r.head)?;
            if is_builtin_atom(&r.head) {
                return Err(builtin_redefined(&r.id, &r.head));
            }
            if r.body.is_empty() {
                return Err(TheoryError::EmptyBody(r.id.clone()));
            }
            note_arity(&r.head, &r.id)?;
            let mut bound = Vec::new();
            for b in &r.body {
                check_atom(&r.id, b)?;
                if let Some((name, arity)) = b.functor()
                    && let Some(expected) = builtin::arity(name)
                {
                    if expected != arity {
                        return Err(TheoryError::BuiltinArity(r.id.clone(), name.to_string()));
                    }
                    for v in b.vars() {
                        if !bound.contains(&v) {
                            return Err(TheoryError::UnboundBuiltin(r.id.clone(), v.to_string(), name.to_string()));
                        }
                    }
                    continue;
                }
                note_arity(b, &r.id)?;
                b.collect_vars(&mut bound);
            }
            for v in r.head.vars() {
                if !bound.contains(&v) {
                    return Err(TheoryError::UnsafeHead(r.id.clone(), v.to_string()));
                }
            }
        }

        let digest = compute_digest(&facts, &rules);
        Ok(Theory { facts, rules, fact_by_id, rule_by_id, digest })
    }

    /// `sha256:<hex>` over the logical content (ids, atoms, rules).
    pub fn digest(&self) -> &str {
        &self.digest
    }

    pub fn facts(&self) -> &[Fact] {
        &self.facts
    }

    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }

    pub fn fact(&self, id: &str) -> Option<&Fact> {
        self.fact_by_id.get(id).map(|&i| &self.facts[i])
    }

    pub fn rule(&self, id: &str) -> Option<&Rule> {
        self.rule_by_id.get(id).map(|&i| &self.rules[i])
    }

    pub fn rule_index(&self, id: &str) -> Option<usize> {
        self.rule_by_id.get(id).copied()
    }

    /// All predicate signatures used in the theory, with their arity.
    pub fn signature(&self) -> BTreeMap<String, usize> {
        let mut sig = BTreeMap::new();
        let mut add = |t: &Term| {
            if let Some((n, a)) = t.functor()
                && builtin::arity(n).is_none()
            {
                sig.insert(n.to_string(), a);
            }
        };
        self.facts.iter().for_each(|f| add(&f.atom));
        for r in &self.rules {
            add(&r.head);
            r.body.iter().for_each(&mut add);
        }
        sig
    }
}

fn check_atom(clause: &str, t: &Term) -> Result<(), TheoryError> {
    match t {
        Term::Sym(_) | Term::App(..) => Ok(()),
        other => Err(TheoryError::NotAnAtom(clause.to_string(), other.to_string())),
    }
}

fn is_builtin_atom(t: &Term) -> bool {
    t.functor().is_some_and(|(n, _)| builtin::arity(n).is_some())
}

fn builtin_redefined(id: &str, t: &Term) -> TheoryError {
    let name = t.functor().map(|(n, _)| n.to_string()).unwrap_or_default();
    TheoryError::BuiltinRedefined(id.to_string(), name)
}

fn compute_digest(facts: &[Fact], rules: &[Rule]) -> String {
    let mut fs: Vec<&Fact> = facts.iter().collect();
    fs.sort_by(|a, b| a.id.cmp(&b.id));
    let mut rs: Vec<&Rule> = rules.iter().collect();
    rs.sort_by(|a, b| a.id.cmp(&b.id));

    let mut text = String::new();
    text.push_str(THEORY_FORMAT);
    text.push('\n');
    for f in fs {
        let _ = writeln!(text, "F {} {}", f.id, f.atom);
    }
    for r in rs {
        let body: Vec<String> = r.body.iter().map(Term::to_string).collect();
        let _ = writeln!(text, "R {} {} :- {}", r.id, r.head, body.join(","));
    }
    sha256_tagged(text.as_bytes())
}

/// `sha256:<lowercase hex>`
pub fn sha256_tagged(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    format!("sha256:{}", hex::encode(h.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fact(id: &str, atom: &str) -> Fact {
        Fact { id: id.into(), atom: Term::parse(atom).unwrap(), meta: Meta::default() }
    }

    fn rule(id: &str, head: &str, body: &[&str]) -> Rule {
        Rule {
            id: id.into(),
            head: Term::parse(head).unwrap(),
            body: body.iter().map(|b| Term::parse(b).unwrap()).collect(),
            meta: Meta::default(),
        }
    }

    #[test]
    fn digest_ignores_order_and_metadata() {
        let a = Theory::new(vec![fact("a", "p(x)"), fact("b", "p(y)")], vec![rule("r", "q(X)", &["p(X)"])]).unwrap();
        let mut f2 = vec![fact("b", "p(y)"), fact("a", "p(x)")];
        f2[0].meta.cite.push("Someone99".into());
        let b = Theory::new(f2, vec![rule("r", "q(X)", &["p(X)"])]).unwrap();
        assert_eq!(a.digest(), b.digest());
        let c = Theory::new(vec![fact("a", "p(x)")], vec![]).unwrap();
        assert_ne!(a.digest(), c.digest());
    }

    #[test]
    fn validation() {
        assert!(matches!(Theory::new(vec![fact("a", "p(X)")], vec![]), Err(TheoryError::NonGroundFact(_))));
        assert!(matches!(Theory::new(vec![], vec![rule("r", "q(X, Y)", &["p(X)"])]), Err(TheoryError::UnsafeHead(..))));
        assert!(matches!(
            Theory::new(vec![], vec![rule("r", "q(X)", &["neq(X, Y)", "p(X)", "p(Y)"])]),
            Err(TheoryError::UnboundBuiltin(..))
        ));
        assert!(matches!(
            Theory::new(vec![fact("a", "p(x)"), fact("b", "p(x, y)")], vec![]),
            Err(TheoryError::ArityMismatch(..))
        ));
        assert!(matches!(
            Theory::new(vec![fact("a", "p(x)"), fact("a", "p(y)")], vec![]),
            Err(TheoryError::DuplicateId(_))
        ));
        assert!(Theory::new(vec![], vec![rule("r", "q(X)", &["p(X)", "p(Y)", "neq(X, Y)"])]).is_ok());
    }
}
