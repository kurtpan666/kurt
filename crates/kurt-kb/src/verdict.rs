//! Yes, no, or not known.
//!
//! That a statement has no derivation does not make it false. Its opposite
//! may be derivable, and then the answer is no; a construction may be known
//! that takes one more ingredient; the question may be a famous open one.
//! And where nothing decides it, some assumption would.

use std::collections::{BTreeMap, BTreeSet};

use kurt_kernel::{Certificate, Fact, Justification, Status, Term, builtin};
use kurt_logic::{EngineError, Model};
use serde::Serialize;

use crate::maps::{WorldStatus, both_primitives, clause, complexity_map, noun, render_fact, sentence, worlds};
use crate::reason::{Proof, contradictions, prove_with_alternatives};
use crate::{Kind, KnowledgeBase};

/// How a question without variables was decided.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Yes,
    No,
    /// Black-box constructions are ruled out, and only those.
    NoBlackBox,
    /// Neither the statement nor its opposite can be derived.
    Open,
    /// A fact about a construction that the knowledge base does not state;
    /// there is nothing to derive it from.
    Unrecorded,
}

/// Something with a name, and the publications that connect it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Named {
    pub id: String,
    pub name: String,
    pub cite: Vec<String>,
}

/// A known construction that takes more than what was asked about.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Together {
    /// What it takes besides.
    pub with: Vec<Named>,
    /// The result, in words.
    pub text: String,
    pub cite: Vec<String>,
}

/// What is known, of the kind that was asked for, about one side.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Side {
    pub heading: String,
    pub items: Vec<Named>,
    /// How many more there are.
    pub more: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct OpenQuestion {
    pub id: String,
    pub name: String,
    pub summary: String,
    /// What stands in the way of answering it.
    pub barriers: Vec<Named>,
}

/// What is known around a statement that has no derivation, or, for a
/// construction that is said to be secure, by what and where.
#[derive(Clone, Debug, Serialize)]
pub struct Around {
    pub goal: Term,
    pub text: String,
    /// What speaks against it: derivations of the opposite.
    pub against: Vec<Proof>,
    pub together: Vec<Together>,
    pub sides: Vec<Side>,
    pub open: Vec<OpenQuestion>,
}

/// An assumption that would decide the question.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Settles {
    pub atom: String,
    pub text: String,
    pub decision: Decision,
    pub cite: Vec<String>,
}

/// Decides the first of the goals that `model` does not derive.
pub fn around(kb: &KnowledgeBase, model: &Model, goals: &[Term]) -> Option<(Decision, Around)> {
    let is_builtin = |t: &Term| t.functor().is_some_and(|(n, _)| builtin::arity(n).is_some());
    let goal = goals.iter().find(|g| !is_builtin(g) && !model.holds(g))?;
    if !goal.is_ground() {
        return None;
    }
    let (decision, against) = opposed(kb, model, goal);
    // What does not exist follows from nothing.
    let gone = decision == Decision::No && parts(goal).0 == "holds";
    let around = Around {
        text: render_fact(kb, goal),
        together: if gone { Vec::new() } else { together(kb, model, goal) },
        sides: if gone { Vec::new() } else { sides(kb, model, goal) },
        open: open_questions(kb, model, goal),
        goal: goal.clone(),
        against,
    };
    Some((decision, around))
}

/// What the security of a construction rests on, where `goals` say that it
/// has some: it is that of a proof, which assumes something and may be in an
/// idealised model.
pub fn behind(kb: &KnowledgeBase, model: &Model, goals: &[Term]) -> Option<Around> {
    const SECURE: [&str; 5] = ["achieves", "has_notion", "grounded", "relies_on", "proved_in"];
    let goal = goals.iter().find(|g| SECURE.contains(&parts(g).0))?;
    let construction = &goal.args()[0];
    // That is no news which the question names.
    let named = |i: &Named| goals.iter().any(|g| g.args().iter().any(|a| a.pretty() == i.id));
    let sides: Vec<Side> =
        proof_of(kb, model, construction).into_iter().filter(|s| !s.items.iter().all(named)).collect();
    (!sides.is_empty()).then(|| Around {
        goal: goal.clone(),
        text: render_fact(kb, goal),
        against: Vec::new(),
        together: Vec::new(),
        sides,
        open: Vec::new(),
    })
}

fn parts(goal: &Term) -> (&str, &[Term]) {
    (goal.functor().map_or("", |(n, _)| n), goal.args())
}

/// The statements that cannot hold together with `goal`.
fn opposites(model: &Model, goal: &Term) -> Vec<Term> {
    let of = |predicate: &str, args: &[&Term]| Term::app(predicate, args.iter().map(|&a| a.clone()).collect());
    match parts(goal) {
        ("implies_bb", [x, y]) => vec![of("bb_separated", &[x, y])],
        ("bb_separated", [x, y]) => vec![of("implies_bb", &[x, y])],
        ("holds", [x]) => vec![of("fails", &[x])],
        ("fails", [x]) => vec![of("holds", &[x])],
        ("subset", [a, b]) => vec![of("not_subset", &[a, b])],
        ("not_subset", [a, b]) => vec![of("subset", &[a, b])],
        ("equal", [a, b]) => vec![of("not_subset", &[a, b]), of("not_subset", &[b, a])],
        ("proper_subset", [a, b]) => vec![of("not_subset", &[a, b]), of("subset", &[b, a])],
        ("notion_implies", [a, b]) => vec![of("notion_separated", &[a, b])],
        ("notion_separated", [a, b]) => vec![of("notion_implies", &[a, b])],
        ("notion_equivalent", [a, b]) => vec![of("notion_separated", &[a, b]), of("notion_separated", &[b, a])],
        ("pq_plausible", [x]) => {
            vec![of("quantum_vulnerable", &[x]), of("broken_by_quantum", &[x]), of("broken_classically", &[x])]
        }
        ("quantum_vulnerable" | "broken_by_quantum", [x]) => vec![of("pq_plausible", &[x])],
        ("falsifiable", [x]) => vec![of("non_falsifiable", &[x])],
        ("grounded", [c]) => vec![of("undermined", &[c])],
        ("undermined", [c]) => vec![of("grounded", &[c])],
        ("achieves" | "has_notion", [c, n]) => {
            // An instance of a primitive has what all its instances have.
            let has = model.facts_of("has_notion", 2).filter(|f| f.args()[0] == *n);
            [n].into_iter().chain(has.map(|f| &f.args()[1])).map(|n| of("lacks", &[c, n])).collect()
        }
        ("lacks", [c, n]) => vec![of("has_notion", &[c, n]), of("achieves", &[c, n])],
        ("malleable", [c]) => {
            let without = |notion: &str| of("has_notion", &[c, &Term::sym(notion)]);
            vec![without("nm_cpa"), without("simulation_extractability"), without("suf_cma")]
        }
        // Ciphertexts that nobody can alter to any purpose nobody can combine,
        // either. Signatures that nobody can alter may still add up.
        ("is_homomorphic" | "homomorphic", [c, ..]) => vec![of("has_notion", &[c, &Term::sym("nm_cpa")])],
        ("deterministic", [c]) => vec![of("has_notion", &[c, &Term::sym("ind_cpa")])],
        // A construction has one kind of setup.
        ("setup", [c, _]) => model.facts_of("setup", 2).filter(|f| f.args()[0] == *c).cloned().collect(),
        _ => Vec::new(),
    }
}

/// What is known that speaks against `goal`, if anything does: that ElGamal
/// lacks IND-CCA2 speaks against its being CCA-secure encryption.
pub fn denial(model: &Model, goal: &Term) -> Option<Term> {
    opposites(model, goal).into_iter().find(|t| model.holds(t))
}

/// What the model has to say against `goal`.
fn opposed(kb: &KnowledgeBase, model: &Model, goal: &Term) -> (Decision, Vec<Proof>) {
    let proof = |t: &Term| model.lookup(t).map(|id| prove_with_alternatives(kb, model, id, 3));
    if let Some(p) = opposites(model, goal).iter().find_map(proof) {
        return (Decision::No, vec![p]);
    }
    let (name, args) = parts(goal);
    let separated = |x: &Term, y: &Term| proof(&Term::app("bb_separated", vec![x.clone(), y.clone()]));
    let bounded = match (name, args) {
        ("implies", [x, y]) => {
            // The one exists and the other does not: no proof technique helps.
            let there = proof(&Term::app("holds", vec![x.clone()]));
            let gone = proof(&Term::app("fails", vec![y.clone()]));
            if let (Some(there), Some(gone)) = (there, gone) {
                return (Decision::No, vec![there, gone]);
            }
            separated(x, y)
        }
        ("equivalent", [x, y]) => separated(x, y).or_else(|| separated(y, x)),
        // From one assumption alone; two might do together what neither does.
        ("holds", [y]) => match model.hypotheses() {
            [h] if h.functor() == Some(("holds", 1)) => separated(&h.args()[0], y),
            _ => None,
        },
        _ => None,
    };
    let stated = [
        "achieves",
        "has_notion",
        "lacks",
        "malleable",
        "is_homomorphic",
        "homomorphic",
        "deterministic",
        "relies_on",
        "depends_on",
        "uses",
        "based_on",
        "proved_in",
        "formalized",
        "setup",
        "pq_alternative",
    ];
    match bounded {
        Some(p) => (Decision::NoBlackBox, vec![p]),
        None if stated.contains(&name) => (Decision::Unrecorded, Vec::new()),
        None => (Decision::Open, Vec::new()),
    }
}

/// Whether `t` does not exist or hold, in the model.
fn gone(model: &Model, t: &Term) -> bool {
    model.holds(&Term::app("fails", vec![t.clone()]))
}

fn named(kb: &KnowledgeBase, t: &Term, cite: &[String]) -> Named {
    Named { id: t.pretty(), name: kb.display(t), cite: cite.to_vec() }
}

/// "One-way functions do not give public-key encryption, but together with
/// indistinguishability obfuscation they do."
fn together(kb: &KnowledgeBase, model: &Model, goal: &Term) -> Vec<Together> {
    let implies = |x: &Term, y: &Term| x == y || model.holds(&Term::app("implies", vec![x.clone(), y.clone()]));
    // What there is to build from: one thing, or all that the hypotheses give.
    let (source, target) = match parts(goal) {
        ("implies" | "implies_bb", [x, y]) => (Some(x), y),
        ("holds", [y]) => (None, y),
        _ => return Vec::new(),
    };
    let has = |p: &Term| match source {
        Some(x) => implies(x, p),
        None => model.holds(&Term::app("holds", vec![p.clone()])),
    };
    let mut out: Vec<Together> = Vec::new();
    let joint = |f: &&Fact| f.atom.functor() == Some(("joint_implies", 2)) && implies(&f.atom.args()[1], target);
    let mut facts: Vec<&Fact> = kb.theory().facts().iter().filter(joint).collect();
    // What gives the target itself before what gives more.
    facts.sort_by_key(|f| f.atom.args()[1] != *target);
    for f in facts {
        let (given, rest): (Vec<&Term>, Vec<&Term>) = f.atom.args()[0].args().iter().partition(|p| has(p));
        // Nothing new if the rest gives it alone, and no help if it cannot be.
        if given.is_empty() || rest.is_empty() || rest.iter().any(|p| implies(p, target) || gone(model, p)) {
            continue;
        }
        let with: Vec<Named> = rest.iter().map(|p| named(kb, p, &[])).collect();
        let covers = |t: &Together| t.with.iter().all(|w| with.contains(w));
        if !out.iter().any(covers) {
            out.push(Together { with, text: render_fact(kb, &f.atom), cite: f.meta.cite.clone() });
        }
    }
    out
}

/// What is `t` by definition (`end` 1), as enhanced trapdoor permutations are
/// trapdoor permutations, or what `t` is by definition (`end` 0).
fn forms<'a>(kb: &'a KnowledgeBase, t: &Term, end: usize) -> Vec<&'a Term> {
    let is_a = |f: &&Fact| f.meta.status == Status::Definition && f.atom.functor() == Some(("implies_bb", 2));
    kb.theory()
        .facts()
        .iter()
        .filter(is_a)
        .filter(|f| f.atom.args()[end] == *t)
        .map(|f| &f.atom.args()[1 - end])
        .collect()
}

/// How many of a list are shown.
const SHOWN: usize = 10;

/// What a construction is said to be built from, or to assume.
const PARTS: [&str; 3] = ["based_on", "relies_on", "uses"];

/// "One-way functions are …", at the start of a line.
fn known(kb: &KnowledgeBase, t: &Term, what: &str) -> String {
    let (name, many) = noun(kb, t);
    sentence(&format!("{name} {} {what}", if many { "are" } else { "is" }))
}

/// The other end of the facts with `end` at position `at`: those that the
/// knowledge base states, or else those that are derived.
fn list(
    kb: &KnowledgeBase,
    model: &Model,
    heading: String,
    predicates: &[&str],
    (at, end): (usize, &Term),
    wanted: &dyn Fn(&Term) -> bool,
) -> Side {
    let fits = |t: &Term| {
        t.functor().is_some_and(|(p, k)| k == 2 && predicates.contains(&p))
            && t.args()[at] == *end
            && t.args()[1 - at] != *end
            && wanted(&t.args()[1 - at])
    };
    let mut items: Vec<Named> = Vec::new();
    for f in kb.theory().facts().iter().filter(|f| fits(&f.atom)) {
        let it = named(kb, &f.atom.args()[1 - at], &f.meta.cite);
        match items.iter_mut().find(|o| o.id == it.id) {
            Some(o) => o.cite.extend(it.cite.into_iter().filter(|c| !o.cite.contains(c)).collect::<Vec<_>>()),
            None => items.push(it),
        }
    }
    if items.is_empty() {
        let derived = model.entries().iter().map(|e| &e.atom).filter(|t| fits(t)).map(|t| &t.args()[1 - at]);
        items = derived.collect::<BTreeSet<_>>().into_iter().map(|t| named(kb, t, &[])).collect();
    }
    let more = items.len().saturating_sub(SHOWN);
    items.truncate(SHOWN);
    Side { heading, items, more }
}

/// What the proof of a construction assumes, and the model it is in.
fn proof_of(kb: &KnowledgeBase, model: &Model, construction: &Term) -> Vec<Side> {
    let side = |what: &str, predicates: &[&str]| {
        list(kb, model, known(kb, construction, what), predicates, (0, construction), &|_| true)
    };
    let sides = [side("stated to rest on", &PARTS), side("proven secure in", &["proved_in"])];
    sides.into_iter().filter(|s| !s.items.is_empty()).collect()
}

/// What the knowledge base states about either side of the goal.
fn sides(kb: &KnowledgeBase, model: &Model, goal: &Term) -> Vec<Side> {
    let n = |t: &Term| noun(kb, t).0;
    let known = |t: &Term, what: &str| known(kb, t, what);
    // Where something is to exist, what does not exist is no source of it.
    let source = |t: &Term| parts(goal).0 != "holds" || !gone(model, t);
    let list = |heading: String, predicates: &[&str], at: usize, end: &Term| {
        list(kb, model, heading, predicates, (at, end), &source)
    };
    const GIVES: [&str; 2] = ["implies_bb", "implies"];
    // Those of a kind with `t` that do what is asked, with what shows it.
    let alike = |heading: String, forms: Vec<&Term>, does: &dyn Fn(&Term) -> Option<Term>| {
        let cite = |t: &Term| kb.theory().facts().iter().find(|f| f.atom == *t).map(|f| f.meta.cite.clone());
        let items = forms.into_iter().filter_map(|t| {
            let shown = does(t)?;
            Some(named(kb, t, &cite(&shown).unwrap_or_default()))
        });
        Side { heading, items: items.collect(), more: 0 }
    };
    let out = match parts(goal) {
        ("implies" | "implies_bb" | "equivalent", [x, y]) => {
            let gives = |a: &Term, b: &Term| {
                let atom = |p: &&str| Term::app(p, vec![a.clone(), b.clone()]);
                GIVES.iter().map(atom).find(|t| a != b && model.holds(t))
            };
            vec![
                alike(format!("Known from a stronger form of {}", n(x)), forms(kb, x, 1), &|s| gives(s, y)),
                alike(known(x, &format!("known to yield a weaker form of {}", n(y))), forms(kb, y, 0), &|w| {
                    gives(x, w)
                }),
                list(known(x, "known to yield"), &GIVES, 0, x),
                list(format!("Known to yield {}", n(y)), &GIVES, 1, y),
            ]
        }
        ("holds", [y]) => {
            let there = |t: &Term| {
                let atom = Term::app("holds", vec![t.clone()]);
                (model.holds(&atom) && !model.hypotheses().contains(&atom)).then_some(atom)
            };
            vec![
                alike(format!("What follows is a weaker form of {}", n(y)), forms(kb, y, 0), &there),
                list("It would follow from any of these".into(), &GIVES, 1, y),
            ]
        }
        ("subset" | "equal" | "not_subset", [a, b]) => vec![
            list(format!("Known to contain {}", n(a)), &["subset"], 0, a),
            list(format!("Known to lie in {}", n(b)), &["subset"], 1, b),
        ],
        ("notion_implies" | "notion_equivalent", [a, b]) => vec![
            list(known(a, "known to imply"), &["notion_implies"], 0, a),
            list(format!("Known to imply {}", n(b)), &["notion_implies"], 1, b),
        ],
        ("achieves" | "has_notion" | "lacks", [c, p]) => {
            const HAS: [&str; 2] = ["achieves", "has_notion"];
            let not = if both_primitives(kb, goal.args()) { "known never to be" } else { "known not to achieve" };
            vec![
                list(known(c, "known to achieve"), &HAS, 0, c),
                list(known(c, not), &["lacks"], 0, c),
                list(format!("Known to achieve {}", n(p)), &HAS, 1, p),
            ]
        }
        ("malleable" | "is_homomorphic" | "deterministic", [c]) => {
            vec![list(known(c, "known to achieve"), &["achieves", "has_notion"], 0, c)]
        }
        ("homomorphic", [c, _]) => vec![list(known(c, "homomorphic in another way"), &["homomorphic"], 0, c)],
        ("relies_on" | "depends_on", [c, a]) => vec![
            list(known(c, "stated to rest on"), &PARTS, 0, c),
            list(format!("Stated to rest on {}", n(a)), &PARTS, 1, a),
        ],
        ("proved_in", [c, m]) => vec![
            list(known(c, "proven secure in"), &["proved_in"], 0, c),
            list(format!("Proven secure in {}", n(m)), &["proved_in"], 1, m),
        ],
        ("grounded" | "undermined", [c]) => proof_of(kb, model, c),
        ("pq_plausible" | "quantum_vulnerable", [c]) => vec![list(known(c, "stated to rest on"), &PARTS, 0, c)],
        ("setup", [c, _]) => vec![list(known(c, "stated to rest on"), &PARTS, 0, c)],
        ("formalized", [c, t]) => vec![
            list(known(c, "formalised in"), &["formalized"], 0, c),
            list(format!("Formalised in {}", n(t)), &["formalized"], 1, t),
        ],
        _ => Vec::new(),
    };
    out.into_iter().filter(|s| !s.items.is_empty()).collect()
}

/// The open questions about just the two things the goal is about.
fn open_questions(kb: &KnowledgeBase, model: &Model, goal: &Term) -> Vec<OpenQuestion> {
    let about: Vec<&Term> = match parts(goal) {
        (_, [x, y]) => vec![x, y],
        ("holds", [y]) => match model.hypotheses() {
            [h] if h.functor() == Some(("holds", 1)) => vec![&h.args()[0], y],
            _ => return Vec::new(),
        },
        _ => return Vec::new(),
    };
    let concerns = |q: &str, x: &Term| kb.holds(&Term::app("concerns", vec![Term::sym(q), x.clone()]));
    kb.concepts()
        .iter()
        .filter(|c| c.kind == Kind::Question && about.iter().all(|x| concerns(&c.id, x)))
        .map(|q| OpenQuestion {
            id: q.id.clone(),
            name: q.name.clone(),
            summary: q.summary.clone(),
            barriers: barriers(kb, &q.id),
        })
        .collect()
}

fn barriers(kb: &KnowledgeBase, question: &str) -> Vec<Named> {
    let stands = |f: &&Fact| f.atom.functor() == Some(("barrier", 2)) && f.atom.args()[1] == Term::sym(question);
    kb.theory().facts().iter().filter(stands).map(|f| named(kb, &f.atom.args()[0], &f.meta.cite)).collect()
}

/// What hypotheses change: "What if P = NP?".
#[derive(Clone, Debug, Serialize)]
pub struct Scenario {
    /// Classes that become one, each set in the order of the knowledge base.
    pub equal: Vec<Vec<Named>>,
    /// Classes that are then known to differ, by the strongest of what
    /// follows: "NP ⊄ BPP" says that P is not NP.
    pub apart: Vec<Named>,
    /// Primitives that exist and assumptions that hold, other than those
    /// that were assumed.
    pub stand: Vec<Named>,
    /// Constructions whose proof of security takes no more than that.
    pub secure: Vec<Named>,
    /// Primitives that do not exist and assumptions that fail.
    pub fall: Vec<Named>,
    /// Constructions whose proof of security takes one of these.
    pub lose: Vec<Named>,
    /// Impagliazzo's worlds, and what excludes them.
    pub worlds: Vec<WorldStatus>,
    pub contradictions: Vec<Proof>,
}

pub fn scenario(kb: &KnowledgeBase, model: &Model) -> Scenario {
    let given = |t: &Term| model.hypotheses().contains(t);
    let all = |predicate: &str, kinds: [Kind; 2]| {
        let of = |c: &crate::Concept| Term::app(predicate, vec![Term::sym(&c.id)]);
        let concepts = kb.concepts().iter().filter(|c| kinds.contains(&c.kind));
        concepts
            .filter(|c| model.holds(&of(c)) && !given(&of(c)) && !kb.holds(&of(c)))
            .map(|c| Named { id: c.id.clone(), name: c.name.clone(), cite: Vec::new() })
            .collect()
    };
    let class = |id: &String| Named { id: id.clone(), name: kb.display(&Term::sym(id)), cite: Vec::new() };
    let merged = complexity_map(kb, model, None).collapses;
    let place = |id: &str| kb.concepts().iter().position(|c| c.id == id);
    Scenario {
        apart: apart(kb, model),
        equal: merged
            .into_iter()
            .map(|mut set| {
                set.sort_by_key(|id| place(id));
                set.iter().map(class).collect()
            })
            .collect(),
        stand: all("holds", [Kind::Primitive, Kind::Assumption]),
        secure: all("grounded", [Kind::Construction, Kind::Protocol]),
        fall: all("fails", [Kind::Primitive, Kind::Assumption]),
        lose: all("undermined", [Kind::Construction, Kind::Protocol]),
        worlds: worlds(kb, model),
        contradictions: contradictions(kb, model),
    }
}

/// The separations of classes that `model` adds, without those that follow
/// from another of them.
fn apart(kb: &KnowledgeBase, model: &Model) -> Vec<Named> {
    let atom = |p: &str, a: &Term, b: &Term| Term::app(p, vec![a.clone(), b.clone()]);
    let within = |a: &Term, b: &Term| a == b || model.holds(&atom("subset", a, b));
    let place = |t: &Term| kb.concepts().iter().position(|c| *t == Term::sym(&c.id));
    let mut new: Vec<(&Term, &Term)> = model
        .facts_of("not_subset", 2)
        .filter(|t| !kb.holds(t) && !model.hypotheses().contains(t))
        .map(|t| (&t.args()[0], &t.args()[1]))
        .collect();
    new.sort_by_key(|(a, b)| (place(a), place(b)));
    // NP ⊄ BPP says as much as PSPACE ⊄ P, and coNP ⊄ BPP says the same.
    let co = |a: &Term, b: &Term| model.holds(&atom("complement", a, b));
    let says = |(a, b): (&Term, &Term), (c, d): (&Term, &Term)| within(a, c) && within(d, b) || co(a, c) && co(b, d);
    let assumed = |t: &&Term| t.functor() == Some(("not_subset", 2));
    let given: Vec<(&Term, &Term)> =
        model.hypotheses().iter().filter(assumed).map(|t| (&t.args()[0], &t.args()[1])).collect();
    let mut out: Vec<(&Term, &Term)> = Vec::new();
    for (i, &x) in new.iter().enumerate() {
        // Of two that say the same, the first one stays.
        if !given.iter().any(|&y| says(y, x))
            && !new.iter().enumerate().any(|(j, &y)| i != j && says(y, x) && (j < i || !says(x, y)))
        {
            out.push(x);
        }
    }
    let text = |a: &Term, b: &Term| {
        if within(b, a) {
            format!("{} ≠ {}", kb.display(b), kb.display(a))
        } else {
            render_fact(kb, &atom("not_subset", a, b))
        }
    };
    out.into_iter()
        .map(|(a, b)| Named { id: atom("not_subset", a, b).pretty(), name: text(a, b), cite: Vec::new() })
        .collect()
}

/// The most published results that a derivation may take to be worth telling.
const AT_MOST: usize = 2;

/// The assumptions that would decide `goal`, among all that the rules speak
/// of: "NP ⊆ BPP would rule out one-way functions" [Gol01]. Of two of a kind
/// the weaker one is listed, and none that only says the goal in other words.
pub fn settles(kb: &KnowledgeBase, goal: &Term, hyps: &[Term]) -> Result<Vec<Settles>, EngineError> {
    // Nothing one could assume tells whether a construction exists.
    if !goal.is_ground()
        || !matches!(parts(goal).0, "holds" | "fails" | "subset" | "not_subset" | "equal" | "proper_subset")
    {
        return Ok(Vec::new());
    }
    let model = kb.model_with(hyps)?;
    if model.holds(goal) || opposed(kb, &model, goal).0 == Decision::No {
        return Ok(Vec::new());
    }
    let mut ends: Vec<(Term, Decision)> = vec![(goal.clone(), Decision::Yes)];
    ends.extend(opposites(&model, goal).into_iter().map(|t| (t, Decision::No)));

    let joint = together(kb, &model, goal);
    let ask = |c: &Term| -> Result<Option<Found>, EngineError> {
        if model.holds(c) || ends.iter().any(|(t, _)| t == c) {
            return Ok(None);
        }
        // What gives the goal, alone or with what is assumed, is told apart.
        if let (("holds", [x]), ("holds", [y])) = (parts(c), parts(goal))
            && (model.holds(&Term::app("implies", vec![x.clone(), y.clone()]))
                || joint.iter().any(|t| matches!(t.with.as_slice(), [w] if w.id == x.pretty())))
        {
            return Ok(None);
        }
        let m = model.assume(std::slice::from_ref(c))?;
        if m.contradictions().len() > model.contradictions().len() {
            return Ok(None);
        }
        let Some((id, decision)) = ends.iter().find_map(|(t, d)| m.lookup(t).map(|id| (id, *d))) else {
            return Ok(None);
        };
        let cert = m.certificate(id);
        let results = published(kb, &cert);
        Ok((1..=AT_MOST).contains(&results.len()).then(|| {
            let cite = results.into_iter().flatten().fold(Vec::new(), |mut out: Vec<String>, c| {
                if !out.contains(&c) {
                    out.push(c);
                }
                out
            });
            Found {
                assumed: c.clone(),
                model: m,
                settles: Settles { atom: c.pretty(), text: clause(kb, c), decision, cite },
            }
        }))
    };
    let candidates = candidates(kb);
    let workers = std::thread::available_parallelism().map_or(1, usize::from).min(8);
    let mut found: Vec<Found> = Vec::new();
    for batch in candidates.chunks(workers) {
        let answers: Vec<_> = std::thread::scope(|s| {
            let running: Vec<_> = batch.iter().map(|c| s.spawn(|| ask(c))).collect();
            // A worker that panicked is asked again here, where the panic is seen.
            running.into_iter().zip(batch).map(|(r, c)| r.join().unwrap_or_else(|_| ask(c))).collect()
        });
        for answer in answers {
            found.extend(answer?);
        }
    }

    let sort = |t: &Term| match (parts(t), t.args().first()) {
        ((_, [_]), Some(Term::Sym(x))) => kb.concept(x).map(|c| c.kind.as_str()).unwrap_or(""),
        _ => "class",
    };
    let weaker = |a: &Found, b: &Found| {
        a.settles.decision == b.settles.decision
            && sort(&a.assumed) == sort(&b.assumed)
            && b.model.holds(&a.assumed)
            && !a.model.holds(&b.assumed)
    };
    let mut out: Vec<&Found> = found.iter().filter(|x| !found.iter().any(|y| weaker(y, x))).collect();
    // The fewer results it takes, the better it explains.
    out.sort_by_key(|f| f.settles.cite.len());
    Ok(out.into_iter().map(|f| f.settles.clone()).collect())
}

struct Found {
    assumed: Term,
    model: Model,
    settles: Settles,
}

/// The published results a derivation takes, by their citations. That one
/// class lies in another is taken for granted.
fn published(kb: &KnowledgeBase, cert: &Certificate) -> Vec<Vec<String>> {
    let mut used: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for l in &cert.lines {
        let (clause, meta) = match &l.by {
            Justification::Axiom { fact } if l.atom.functor() != Some(("subset", 2)) => {
                (fact, kb.theory().fact(fact).map(|f| &f.meta))
            }
            Justification::Rule { rule, .. } => (rule, kb.theory().rule(rule).map(|r| &r.meta)),
            _ => continue,
        };
        if let Some(m) = meta.filter(|m| !m.cite.is_empty()) {
            used.insert(clause, m.cite.clone());
        }
    }
    used.into_values().collect()
}

/// What one could assume: the conditions that the rules name.
fn candidates(kb: &KnowledgeBase) -> Vec<Term> {
    let speaks_of =
        |t: &&Term| t.is_ground() && matches!(t.functor(), Some(("holds" | "fails", 1) | ("subset" | "not_subset", 2)));
    // Advice is about papers, not about what is so.
    let rules = kb.theory().rules().iter().filter(|r| parts(&r.head).0 != "advise");
    rules.flat_map(|r| r.body.iter().filter(speaks_of)).cloned().collect::<BTreeSet<_>>().into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reason::parse_hypotheses;

    fn kb() -> KnowledgeBase {
        KnowledgeBase::load().unwrap()
    }

    fn ask(kb: &KnowledgeBase, goal: &str, hyps: &[&str]) -> (Decision, Around) {
        let hyps = parse_hypotheses(&hyps.iter().map(|h| h.to_string()).collect::<Vec<_>>()).unwrap();
        around(kb, &kb.model_with(&hyps).unwrap(), &[Term::parse(goal).unwrap()]).unwrap()
    }

    #[test]
    fn no_is_the_opposite_derived() {
        let kb = kb();
        for (goal, hyps, decision, opposite) in [
            ("implies_bb(owf, pke)", vec![], Decision::No, "bb_separated(owf, pke)"),
            ("implies(owf, pke)", vec![], Decision::NoBlackBox, "bb_separated(owf, pke)"),
            ("holds(owf)", vec!["subset(np, p)"], Decision::No, "fails(owf)"),
            ("holds(key_agreement)", vec!["holds(owf)"], Decision::NoBlackBox, "bb_separated(owf, key_agreement)"),
            ("notion_implies(ind_cpa, ind_cca2)", vec![], Decision::No, "notion_separated(ind_cpa, ind_cca2)"),
            ("pq_plausible(groth16)", vec![], Decision::No, "quantum_vulnerable(groth16)"),
            ("setup(groth16, transparent)", vec![], Decision::No, "setup(groth16, circuit_specific)"),
            ("equal(p, exp)", vec![], Decision::No, "not_subset(exp, p)"),
            ("quantum_vulnerable(labrador)", vec![], Decision::No, "pq_plausible(labrador)"),
        ] {
            let (d, a) = ask(&kb, goal, &hyps);
            assert_eq!(d, decision, "{goal}");
            assert_eq!(a.against[0].pretty, opposite);
            assert!(a.against.iter().all(|p| p.verified), "{goal}");
        }
        // Where the one exists and the other does not, neither gives the other.
        let (d, a) = ask(&kb, "implies(owf, key_agreement)", &["holds(owf)", "fails(key_agreement)"]);
        assert_eq!((d, a.against.len()), (Decision::No, 2));
        // Two assumptions may do together what neither does alone.
        assert_eq!(ask(&kb, "holds(io)", &["holds(owf)", "holds(lwe)"]).0, Decision::Open);
    }

    #[test]
    fn what_is_known_around_it() {
        let kb = kb();
        let (_, a) = ask(&kb, "implies(owf, pke)", &[]);
        let with: Vec<&str> = a.together.iter().flat_map(|t| &t.with).map(|n| n.id.as_str()).collect();
        assert_eq!(with, ["io"], "one-way functions and obfuscation do it");
        assert_eq!(a.together[0].cite, ["SW14"]);
        assert_eq!(a.sides.len(), 2);
        assert_eq!(a.sides[0].heading, "One-way functions are known to yield");
        assert_eq!(a.sides[1].heading, "Known to yield public-key encryption (IND-CPA)");
        assert!(a.sides[1].items.iter().any(|n| n.id == "ddh" && n.cite == ["Elg85"]));

        let (d, a) = ask(&kb, "equal(p, np)", &[]);
        assert_eq!(d, Decision::Open);
        assert_eq!(a.open[0].id, "p_vs_np");
        assert!(a.open[0].barriers.iter().any(|b| b.id == "relativization_barrier" && b.cite == ["BGS75"]));

        // Whether PLONK uses FRI is not a theorem to look for: what it does use is stated.
        let (d, a) = ask(&kb, "depends_on(plonk, fri)", &[]);
        assert_eq!((d, a.sides[0].items[0].id.as_str()), (Decision::Unrecorded, "kzg"));
    }

    /// What is known of a stronger or a weaker form comes first: of enhanced
    /// trapdoor permutations, where trapdoor permutations were asked about.
    #[test]
    fn other_forms_of_the_same() {
        let kb = kb();
        let sides = |goal: &str, hyps: &[&str]| {
            let (_, a) = ask(&kb, goal, hyps);
            let ids = |s: &Side| s.items.iter().map(|n| n.id.clone()).collect::<Vec<_>>().join(", ");
            a.sides.iter().map(|s| format!("{}: {}", s.heading, ids(s))).collect::<Vec<_>>()
        };
        assert_eq!(sides("implies(tdp, ot)", &[])[0], "Known from a stronger form of trapdoor permutations: etdp");
        assert_eq!(
            sides("implies(lwe, fhe)", &[])[0],
            "Learning with errors is known to yield a weaker form of fully homomorphic encryption: leveled_fhe"
        );
        assert_eq!(
            sides("holds(fhe)", &["holds(lwe)"])[0],
            "What follows is a weaker form of fully homomorphic encryption: leveled_fhe"
        );
        let (_, a) = ask(&kb, "implies(lwe, fhe)", &[]);
        assert_eq!(a.together[0].with.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(), ["circular_security"]);
    }

    /// Nothing follows from what does not exist or hold.
    #[test]
    fn sources_that_are_left() {
        let kb = kb();
        let from = |hyps: &[&str]| {
            let (_, a) = ask(&kb, "holds(owf)", hyps);
            a.sides[0].items.iter().map(|n| n.id.clone()).collect::<Vec<_>>()
        };
        assert!(["dl", "factoring", "lpn"].iter().all(|a| from(&[]).iter().any(|i| i == a)));
        let left = from(&["quantum_adversary"]);
        assert!(left.iter().any(|i| i == "lpn") && !left.iter().any(|i| i == "dl" || i == "factoring"), "{left:?}");
    }

    /// Whoever breaks an assumption takes the proofs away that rest on it.
    #[test]
    fn what_loses_its_proof() {
        let kb = kb();
        let lose = |h: &str| {
            let model = kb.model_with(&parse_hypotheses(&[h.into()]).unwrap()).unwrap();
            scenario(&kb, &model).lose.iter().map(|n| n.id.clone()).collect::<Vec<_>>()
        };
        assert_eq!(lose("fails(lwe)"), ["gpv_ibe", "regev_pke", "ml_kem", "ml_dsa"]);
        assert_eq!(lose("fails(factoring)"), ["goldwasser_micali", "paillier", "rsa_oaep", "rsa_fdh"]);
        // PLONK is built from KZG.
        assert_eq!(lose("fails(q_sdh)"), ["boneh_boyen_signature", "kzg", "plonk", "marlin", "caulk"]);
        // Groth-Sahai proofs have an instantiation under either assumption.
        assert!(lose("fails(dlin)").is_empty() && lose("fails(sxdh)").is_empty());
        assert!(lose("fails(dl)").contains(&"groth_sahai".to_string()));
        let quantum = lose("quantum_adversary");
        assert!(quantum.contains(&"groth16".to_string()));
        assert!(!["stark", "ml_kem", "lamport"].iter().any(|c| quantum.contains(&c.to_string())), "{quantum:?}");
        assert!(lose("holds(lwe)").is_empty());
        // What the scheme rests on, if nothing says that it falls.
        let (d, a) = ask(&kb, "undermined(schnorr)", &["fails(ddh)"]);
        assert_eq!((d, a.sides[0].items[0].id.as_str()), (Decision::Open, "dl"));
    }

    /// A proof without an idealised model says that an assumption gives what
    /// the scheme achieves, which is then on record of the assumption, too.
    #[test]
    fn what_a_proof_shows_of_its_assumption() {
        let kb = kb();
        let known = |goal: &str| kb.holds(&Term::parse(goal).unwrap());
        let mut missing = Vec::new();
        for t in kb.base().facts_of("proved_in", 2).filter(|t| t.args()[1] == Term::sym("standard_model")) {
            let c = t.args()[0].pretty();
            let of = |p: &str| {
                let all = kb.base().facts_of(p, 2).filter(|f| f.args()[0].pretty() == c);
                all.map(|f| f.args()[1].pretty()).collect::<Vec<_>>()
            };
            let (rests, uses) = (of("based_on"), of("uses"));
            let from = || rests.iter().chain(&uses);
            for p in of("achieves") {
                if from().any(|a| *a == p || known(&format!("implies({a}, {p})"))) {
                    continue;
                }
                // "PKE and NIZKs give CCA-secure encryption."
                let all: Vec<String> = from().map(|a| format!("holds({a})")).collect();
                let model = kb.model_with(&parse_hypotheses(&all).unwrap()).unwrap();
                if !model.holds(&Term::parse(&format!("holds({p})")).unwrap()) {
                    missing.push(format!("{c}: {p} from {rests:?} {uses:?}"));
                }
            }
        }
        assert!(missing.is_empty(), "{missing:#?}");
    }

    /// The other way round: what is proven secure from an assumption.
    #[test]
    fn what_has_its_proof() {
        let kb = kb();
        let given = |h: &str| kb.model_with(&parse_hypotheses(&[h.into()]).unwrap()).unwrap();
        let secure = |h: &str| scenario(&kb, &given(h)).secure.iter().map(|n| n.id.clone()).collect::<Vec<_>>();
        let has = |h: &str, c: &str| secure(h).iter().any(|i| i == c);
        // DDH gives one-way functions, and what is built from them.
        for c in ["ggm_construction", "gcm", "naor_commitment", "pedersen", "elgamal", "cramer_shoup", "schnorr"] {
            assert!(has("holds(ddh)", c), "{c}");
        }
        assert!(!["paillier", "ml_kem", "one_time_pad"].iter().any(|c| has("holds(ddh)", c)));
        assert!(!has("holds(cdh)", "elgamal") && has("holds(cdh)", "schnorr") && has("holds(cdh)", "bls_signature"));
        // Either assumption is enough for Groth-Sahai proofs.
        assert!(has("holds(sxdh)", "groth_sahai") && has("holds(dlin)", "groth_sahai"));
        assert!(has("holds(rlwe)", "ml_dsa") && !has("holds(sis)", "ml_dsa"));
        assert!(secure("fails(lwe)").is_empty());

        // Whatever else a proof relies on must hold as well: no assumption of
        // a component or of a second step is forgotten.
        let of = |p: &str| {
            let pair = |t: &Term| (t.args()[0].clone(), t.args()[1].clone());
            kb.base().facts_of(p, 2).map(pair).collect::<Vec<_>>()
        };
        let (based, relies) = (of("based_on"), of("relies_on"));
        let assumed: BTreeSet<Term> = based.iter().map(|(_, a)| a.clone()).collect();
        for a in &assumed {
            let model = given(&format!("holds({})", a.pretty()));
            let holds = |p: &str, x: &Term| model.holds(&Term::app(p, vec![x.clone()]));
            for (c, b) in relies.iter().filter(|(c, _)| *c != Term::sym("groth_sahai")) {
                assert!(
                    !holds("grounded", c) || holds("holds", b),
                    "{} under {}: {}",
                    c.pretty(),
                    a.pretty(),
                    b.pretty()
                );
            }
            for (c, _) in based.iter().filter(|(_, b)| b == a) {
                assert!(holds("grounded", c), "{} under {}", c.pretty(), a.pretty());
            }
        }
    }

    /// That a construction is secure is told with what for.
    #[test]
    fn what_is_behind_a_yes() {
        let kb = kb();
        let sides = |goal: &str, hyps: &[&str]| {
            let hyps: Vec<String> = hyps.iter().map(|h| h.to_string()).collect();
            let r = crate::reason::ask(&kb, goal, &hyps, 10).unwrap();
            assert_eq!(r.decision, Some(Decision::Yes), "{goal}");
            let ids = |s: &Side| s.items.iter().map(|n| n.id.clone()).collect::<Vec<_>>().join(", ");
            let around = r.around.map(|a| a.sides).unwrap_or_default();
            around.iter().map(|s| format!("{}: {}", s.heading, ids(s))).collect::<Vec<_>>()
        };
        assert_eq!(
            sides("achieves(elgamal, pke)", &[]),
            ["ElGamal encryption is stated to rest on: ddh", "ElGamal encryption is proven secure in: standard_model"]
        );
        assert_eq!(
            sides("achieves(rsa_oaep, pke_cca), grounded(rsa_oaep)", &["holds(rsa)"]),
            ["RSA-OAEP is stated to rest on: rsa", "RSA-OAEP is proven secure in: rom"]
        );
        // What the question names is no news.
        assert_eq!(sides("relies_on(elgamal, ddh)", &[]), ["ElGamal encryption is proven secure in: standard_model"]);
        assert_eq!(sides("proved_in(rsa_oaep, rom)", &[]), ["RSA-OAEP is stated to rest on: rsa"]);
        assert_eq!(sides("implies(owf, prg)", &[]), [""; 0]);
    }

    #[test]
    fn what_a_hypothesis_changes() {
        let kb = kb();
        let what_if = |h: &str| scenario(&kb, &kb.model_with(&parse_hypotheses(&[h.into()]).unwrap()).unwrap());
        let ids = |v: &[Named]| v.iter().map(|n| n.id.clone()).collect::<Vec<_>>();
        let s = what_if("subset(np, p)");
        assert!(s.equal.iter().any(|set| ids(set).starts_with(&["p".into()]) && ids(set).contains(&"ph".into())));
        assert!(s.stand.is_empty() && ids(&s.fall).contains(&"owf".into()) && ids(&s.fall).contains(&"lwe".into()));
        let left: Vec<&str> = s.worlds.iter().filter(|w| w.excluded.is_none()).map(|w| w.id.as_str()).collect();
        assert_eq!(left, ["algorithmica"]);

        let s = what_if("holds(owf)");
        assert!(ids(&s.stand).contains(&"signature".into()), "{:?}", s.stand);
        assert!(!ids(&s.stand).contains(&"owf".into()), "it was assumed");
        // Then everything provable is provable in zero knowledge, and nothing
        // obfuscates every program.
        assert_eq!(s.equal.iter().map(|e| ids(e)).collect::<Vec<_>>(), [["pspace", "ip", "czk", "qip"]]);
        assert_eq!(ids(&s.fall), ["vbb_obfuscation"]);
        // The strongest of what follows, and that P is not NP goes without saying.
        assert_eq!(s.apart.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(), ["NP ⊄ BPP"]);
        let named = |h: &str| what_if(h).apart.iter().map(|n| n.name.clone()).collect::<Vec<_>>();
        assert_eq!(named("holds(eth)"), ["P ≠ NP"]);
        assert_eq!(named("subset(np, p)"), ["NP ≠ EXP"]);
        assert!(named("not_subset(np, p)").is_empty(), "that is what was assumed");
        assert!(s.contradictions.is_empty());
        assert!(s.worlds.iter().any(|w| w.id == "minicrypt" && w.at_least.is_some()));
        assert!(!what_if("subset(exp, p)").contradictions.is_empty(), "the time hierarchy theorem");

        // A construction that is assumed closes the world between the two.
        let out = |h: &str| {
            let s = what_if(h);
            s.worlds.iter().filter(|w| w.excluded.is_some()).map(|w| w.id.clone()).collect::<Vec<_>>()
        };
        assert_eq!(out("implies(owf, key_agreement)"), ["minicrypt"]);
        assert_eq!(out("implies(owf, pke)"), ["minicrypt"]);
        assert_eq!(out("implies(distnp_hard, owf)"), ["pessiland"]);
    }

    #[test]
    fn what_would_settle_it() {
        let kb = kb();
        let ask = |goal: &str, hyps: &[&str]| {
            let hyps = parse_hypotheses(&hyps.iter().map(|h| h.to_string()).collect::<Vec<_>>()).unwrap();
            let all = settles(&kb, &Term::parse(goal).unwrap(), &hyps).unwrap();
            let mut said: Vec<String> =
                all.iter().map(|s| format!("{:?} if {} [{}]", s.decision, s.atom, s.cite.join(", "))).collect();
            said.sort();
            said
        };
        // One-way functions, and even NP problems that are hard on average,
        // separate P from NP, and so does a lower bound for 3-SAT.
        assert_eq!(
            ask("equal(p, np)", &[]),
            ["No if holds(distnp_hard) [Imp95]", "No if holds(eth) [AB09]", "No if holds(owf) [Gol01]"]
        );
        // The other direction, but no list of what gives one-way functions.
        assert_eq!(ask("holds(owf)", &[]), ["No if fails(distnp_hard) [Imp95]", "No if subset(np, bpp) [Gol01]"]);
        assert_eq!(ask("equal(bpp, p)", &[]), ["Yes if holds(e_circuit_lb) [IW97]", "Yes if subset(np, p) [Sto76]"]);
        // Karp and Lipton for the weakest inclusion, and not for each that is stronger.
        assert_eq!(
            ask("subset(ph, sigma2)", &[]),
            ["Yes if subset(conp, am) [BHZ87]", "Yes if subset(np, ppoly) [KL80]"]
        );
        // What is decided needs nothing to settle it, and nothing that goes
        // against the hypotheses is proposed.
        assert!(ask("holds(owf)", &["subset(np, p)"]).is_empty());
        assert!(ask("holds(key_agreement)", &["holds(owf)"]).is_empty());
        assert!(ask("implies(owf, pke)", &[]).is_empty(), "no hypothesis about existence gives a construction");
    }
}
