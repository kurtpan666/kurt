//! Graph views of the knowledge base: the map of cryptographic primitives,
//! the inclusion diagram of complexity classes and Impagliazzo's worlds, each
//! evaluated under a set of hypotheses.

use std::collections::{BTreeMap, HashMap};

use kurt_kernel::Term;
use kurt_logic::Model;
use serde::Serialize;

use crate::reason::{Proof, prove};
use crate::{Kind, KnowledgeBase};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeStatus {
    Unknown,
    Holds,
    Fails,
    Conflict,
}

#[derive(Clone, Debug, Serialize)]
pub struct Node {
    pub id: String,
    pub label: String,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub world: Option<String>,
    pub status: NodeStatus,
    pub tags: Vec<String>,
    /// For condensed class nodes: every class in the equivalence class.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<String>,
    /// The node merged or changed because of the hypotheses.
    pub changed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EdgeKind {
    /// Fully black-box construction.
    BlackBox,
    /// Construction or reduction not known to be black-box.
    Implies,
    /// Black-box separation.
    Separation,
    /// Input of a joint construction.
    JointIn,
    /// Output of a joint construction.
    JointOut,
    /// A ⊆ B.
    Subset,
    /// A ⊊ B.
    Proper,
}

#[derive(Clone, Debug, Serialize)]
pub struct Edge {
    pub from: String,
    pub to: String,
    pub kind: EdgeKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fact: Option<String>,
    pub cite: Vec<String>,
    /// Only present because of the hypotheses.
    pub hypothetical: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
}

fn status_of(model: &Model, id: &str) -> NodeStatus {
    let h = model.holds(&Term::app("holds", vec![Term::sym(id)]));
    let f = model.holds(&Term::app("fails", vec![Term::sym(id)]));
    match (h, f) {
        (true, true) => NodeStatus::Conflict,
        (true, false) => NodeStatus::Holds,
        (false, true) => NodeStatus::Fails,
        (false, false) => NodeStatus::Unknown,
    }
}

fn concept_node(kb: &KnowledgeBase, model: &Model, id: &str) -> Node {
    let c = kb.concept(id);
    Node {
        id: id.to_string(),
        label: c.map(|c| c.name.clone()).unwrap_or_else(|| id.to_string()),
        kind: c.map(|c| c.kind.as_str().to_string()).unwrap_or_else(|| "unknown".into()),
        world: c.and_then(|c| c.world.clone()),
        status: status_of(model, id),
        tags: c.map(|c| c.tags.clone()).unwrap_or_default(),
        members: Vec::new(),
        changed: false,
    }
}

/// The primitive/assumption map: direct facts of the theory as edges, joint
/// constructions as small hyperedge nodes, and node status under `model`.
pub fn crypto_map(kb: &KnowledgeBase, model: &Model) -> Graph {
    let mut nodes: BTreeMap<String, Node> = BTreeMap::new();
    let mut edges = Vec::new();
    let ensure = |nodes: &mut BTreeMap<String, Node>, id: &str| {
        if !nodes.contains_key(id) {
            nodes.insert(id.to_string(), concept_node(kb, model, id));
        }
    };
    for f in kb.theory().facts() {
        let Some((pred, 2)) = f.atom.functor() else {
            continue;
        };
        let args = f.atom.args();
        let kind = match pred {
            "implies_bb" => EdgeKind::BlackBox,
            "implies" => EdgeKind::Implies,
            "bb_separated" => EdgeKind::Separation,
            "joint_implies" => EdgeKind::JointOut,
            _ => continue,
        };
        let Term::Sym(to) = &args[1] else { continue };
        if kind == EdgeKind::JointOut {
            let Term::App(_, parts) = &args[0] else {
                continue;
            };
            let jid = format!("joint:{}", args[0]);
            let label = parts.iter().map(|p| kb.display(p)).collect::<Vec<_>>().join(" + ");
            nodes.entry(jid.clone()).or_insert_with(|| Node {
                id: jid.clone(),
                label,
                kind: "joint".into(),
                world: None,
                status: NodeStatus::Unknown,
                tags: Vec::new(),
                members: parts.iter().map(Term::to_string).collect(),
                changed: false,
            });
            for p in parts.iter() {
                if let Term::Sym(s) = p {
                    ensure(&mut nodes, s);
                    edges.push(Edge {
                        from: s.to_string(),
                        to: jid.clone(),
                        kind: EdgeKind::JointIn,
                        fact: None,
                        cite: Vec::new(),
                        hypothetical: false,
                    });
                }
            }
            ensure(&mut nodes, to);
            edges.push(Edge {
                from: jid,
                to: to.to_string(),
                kind,
                fact: Some(f.id.clone()),
                cite: f.meta.cite.clone(),
                hypothetical: false,
            });
            continue;
        }
        let Term::Sym(from) = &args[0] else { continue };
        let relevant = |id: &str| {
            kb.concept(id).is_some_and(|c| {
                matches!(c.kind, Kind::Primitive | Kind::Assumption) || (c.kind == Kind::Model && id == "random_oracle")
            })
        };
        if !relevant(from) || !relevant(to) {
            continue;
        }
        ensure(&mut nodes, from);
        ensure(&mut nodes, to);
        edges.push(Edge {
            from: from.to_string(),
            to: to.to_string(),
            kind,
            fact: Some(f.id.clone()),
            cite: f.meta.cite.clone(),
            hypothetical: false,
        });
    }
    Graph { nodes: nodes.into_values().collect(), edges }
}

#[derive(Clone, Debug, Serialize)]
pub struct ClassMap {
    pub graph: Graph,
    /// Groups of classes that are equal (under the hypotheses).
    pub equalities: Vec<Vec<String>>,
    /// Equalities that only hold because of the hypotheses.
    pub collapses: Vec<Vec<String>>,
    pub separations: Vec<(String, String)>,
    pub contradictions: Vec<Proof>,
}

/// The Hasse diagram of complexity classes under `model`: equal classes are
/// merged, edges are the transitive reduction of ⊆, and an edge is proper
/// when a separation is known.
pub fn complexity_map(kb: &KnowledgeBase, model: &Model, focus: Option<&[String]>) -> ClassMap {
    let classes: Vec<String> = kb
        .concepts()
        .iter()
        .filter(|c| c.kind == Kind::Class)
        .map(|c| c.id.clone())
        .filter(|id| focus.is_none_or(|f| f.iter().any(|x| x == id)))
        .collect();
    let idx: HashMap<&str, usize> = classes.iter().enumerate().map(|(i, c)| (c.as_str(), i)).collect();
    let n = classes.len();
    let sub = |m: &Model, a: usize, b: usize| {
        a == b || m.holds(&Term::app("subset", vec![Term::sym(&classes[a]), Term::sym(&classes[b])]))
    };
    let nsub = |m: &Model, a: usize, b: usize| {
        m.holds(&Term::app("not_subset", vec![Term::sym(&classes[a]), Term::sym(&classes[b])]))
    };

    let base = kb.base();
    let mut reach = vec![vec![false; n]; n];
    let mut base_reach = vec![vec![false; n]; n];
    for a in 0..n {
        for b in 0..n {
            reach[a][b] = sub(model, a, b);
            base_reach[a][b] = sub(base, a, b);
        }
    }

    // Equivalence classes (strongly connected components of ⊆, which is
    // transitively closed, so mutual reachability suffices).
    let mut comp = vec![usize::MAX; n];
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for a in 0..n {
        if comp[a] != usize::MAX {
            continue;
        }
        let g: Vec<usize> = (0..n).filter(|&b| reach[a][b] && reach[b][a]).collect();
        for &b in &g {
            comp[b] = groups.len();
        }
        groups.push(g);
    }
    let gid = |g: &[usize]| classes[g[0]].clone();
    let k = groups.len();
    let greach = |x: usize, y: usize| groups[x].iter().any(|&a| groups[y].iter().any(|&b| reach[a][b]));

    let mut nodes = Vec::new();
    let mut equalities = Vec::new();
    let mut collapses = Vec::new();
    for g in &groups {
        let members: Vec<String> = g.iter().map(|&i| classes[i].clone()).collect();
        let base_equal = g.iter().all(|&a| g.iter().all(|&b| base_reach[a][b] && base_reach[b][a]));
        if g.len() > 1 {
            equalities.push(members.clone());
            if !base_equal {
                collapses.push(members.clone());
            }
        }
        let label = g.iter().map(|&i| kb.display(&Term::sym(&classes[i]))).collect::<Vec<_>>().join(" = ");
        let first = kb.concept(&classes[g[0]]);
        nodes.push(Node {
            id: gid(g),
            label,
            kind: "class".into(),
            world: None,
            status: NodeStatus::Unknown,
            tags: first.map(|c| c.tags.clone()).unwrap_or_default(),
            members: if g.len() > 1 { members } else { Vec::new() },
            changed: !base_equal,
        });
    }

    let mut edges = Vec::new();
    for x in 0..k {
        for y in 0..k {
            if x == y || !greach(x, y) {
                continue;
            }
            // Transitive reduction.
            let redundant = (0..k).any(|z| z != x && z != y && greach(x, z) && greach(z, y));
            if redundant {
                continue;
            }
            let proper = groups[y].iter().any(|&b| groups[x].iter().any(|&a| nsub(model, b, a)));
            let hypothetical = !groups[x].iter().any(|&a| groups[y].iter().any(|&b| base_reach[a][b]));
            let fact = format!("subset({},{})", classes[groups[x][0]], classes[groups[y][0]]);
            let cite = kb.theory().fact(&fact).map(|f| f.meta.cite.clone()).unwrap_or_default();
            edges.push(Edge {
                from: gid(&groups[x]),
                to: gid(&groups[y]),
                kind: if proper { EdgeKind::Proper } else { EdgeKind::Subset },
                fact: kb.theory().fact(&fact).map(|_| fact),
                cite,
                hypothetical,
            });
        }
    }

    let mut separations = Vec::new();
    for a in 0..n {
        for b in 0..n {
            if a != b && nsub(model, a, b) && comp[a] != comp[b] {
                separations.push((classes[a].clone(), classes[b].clone()));
            }
        }
    }

    let contradictions = model
        .contradictions()
        .into_iter()
        .filter(|&f| {
            model.entry(f).atom.args().iter().all(|a| matches!(a, Term::Sym(s) if idx.contains_key(s.as_ref())))
                && model.entry(f).atom.functor().is_some_and(|(p, _)| p == "inconsistent_class")
        })
        .map(|f| prove(kb, model, f))
        .collect();

    ClassMap { graph: Graph { nodes, edges }, equalities, collapses, separations, contradictions }
}

#[derive(Clone, Debug, Serialize)]
pub struct WorldStatus {
    pub id: String,
    pub name: String,
    pub summary: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub excluded: Option<Proof>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at_least: Option<Proof>,
}

pub const WORLDS: [&str; 6] = ["algorithmica", "heuristica", "pessiland", "minicrypt", "cryptomania", "obfustopia"];

/// Impagliazzo's worlds (plus Obfustopia), each marked excluded or as a lower
/// bound when the hypotheses decide it.
pub fn worlds(kb: &KnowledgeBase, model: &Model) -> Vec<WorldStatus> {
    WORLDS
        .iter()
        .map(|w| {
            let c = kb.concept(w);
            let find = |pred: &str| model.lookup(&Term::app(pred, vec![Term::sym(w)])).map(|id| prove(kb, model, id));
            WorldStatus {
                id: w.to_string(),
                name: c.map(|c| c.name.clone()).unwrap_or_else(|| w.to_string()),
                summary: c.map(|c| c.summary.clone()).unwrap_or_default(),
                excluded: find("excluded"),
                at_least: find("at_least"),
            }
        })
        .collect()
}

/// A readable sentence for common predicates.
pub fn render_fact(kb: &KnowledgeBase, atom: &Term) -> String {
    sentence(&clause(kb, atom))
}

/// The same within a sentence: "if one-way functions exist".
pub fn clause(kb: &KnowledgeBase, atom: &Term) -> String {
    // A name in a formula, and a noun among words.
    let d = |i: usize| kb.display(&atom.args()[i]);
    let n = |i: usize| noun(kb, &atom.args()[i]).0;
    // The first argument with a verb.
    let v = |one: &str, several: &str| {
        let (name, many) = noun(kb, &atom.args()[0]);
        format!("{name} {}", if many { several } else { one })
    };
    match atom.functor() {
        Some(("implies_bb", 2)) => format!("{} → {} (black-box)", d(0), d(1)),
        Some(("implies", 2)) => format!("{} ⇒ {}", d(0), d(1)),
        Some(("bb_separated", 2)) => {
            // An assumption is not constructed.
            let assumption =
                matches!(&atom.args()[1], Term::Sym(y) if kb.concept(y).is_some_and(|c| c.kind == Kind::Assumption));
            format!(
                "no {} of {} from {}",
                if assumption { "black-box proof" } else { "black-box construction" },
                n(1),
                n(0)
            )
        }
        Some(("joint_implies", 2)) => format!("{} ⇒ {}", d(0), d(1)),
        Some(("equivalent", 2)) => format!("{} ⇔ {}", d(0), d(1)),
        Some(("subset", 2)) => format!("{} ⊆ {}", d(0), d(1)),
        Some(("not_subset", 2)) => format!("{} ⊄ {}", d(0), d(1)),
        Some(("proper_subset", 2)) => format!("{} ⊊ {}", d(0), d(1)),
        Some(("equal", 2)) => format!("{} = {}", d(0), d(1)),
        Some(("member", 2)) => format!("{} ∈ {}", d(0), d(1)),
        Some(("complete", 2)) => format!("{} {}-complete", v("is", "are"), d(1)),
        Some(("achieves", 2)) if both_primitives(kb, atom.args()) => format!("{} {}", v("is", "are"), n(1)),
        Some(("achieves", 2)) => instance(kb, &atom.args()[0], &atom.args()[1]),
        Some(("has_notion", 2)) => format!("{} {}", v("achieves", "achieve"), n(1)),
        Some(("lacks", 2)) if both_primitives(kb, atom.args()) => format!("{} never {}", v("is", "are"), n(1)),
        // "The Pedersen commitment is not a statistically binding commitment."
        Some(("lacks", 2)) if is_primitive(kb, &atom.args()[1]) => {
            let (name, many) = noun(kb, &atom.args()[0]);
            let of = &atom.args()[1];
            format!(
                "{name} {} not {}",
                if many { "are" } else { "is" },
                if many { noun(kb, of).0 } else { one_of(kb, of) }
            )
        }
        Some(("lacks", 2)) => format!("{} not achieve {}", v("does", "do"), n(1)),
        Some(("malleable", 1)) => format!("{} malleable", v("is", "are")),
        Some(("deterministic", 1)) => format!("{} deterministic", v("is", "are")),
        Some(("is_homomorphic", 1)) => format!("{} homomorphic", v("is", "are")),
        Some(("homomorphic", 2)) => format!("{} {}", v("is", "are"), homomorphic(&atom.args()[1])),
        Some(("based_on", 2)) => format!("{} on {}", v("relies", "rely"), n(1)),
        Some(("relies_on", 2)) => format!("{} on {}", v("ultimately relies", "ultimately rely"), n(1)),
        Some(("uses", 2)) => format!("{} {}", v("uses", "use"), n(1)),
        Some(("depends_on", 2)) => format!("{} on {}", v("depends", "depend"), n(1)),
        Some(("proved_in", 2)) => format!("{} proven secure in {}", v("is", "are"), n(1)),
        Some(("setup", 2)) => format!("{} a {} setup", v("has", "have"), d(1).replace('_', "-")),
        Some(("pq_alternative", 2)) => format!("post-quantum alternative to {}: {}", n(0), d(1)),
        Some(("formalized", 2)) => format!("{} formalised in {}", v("is", "are"), d(1)),
        Some(("notion_implies", 2)) => format!("{} {}", v("implies", "imply"), n(1)),
        Some(("notion_separated", 2)) => format!("{} not imply {}", v("does", "do"), n(1)),
        Some(("barrier", 2)) => format!("{} {}", v("blocks", "block"), n(1)),
        Some(("concerns", 2)) => format!("open question about {}: {}", n(1), d(0)),
        Some(("broken_by_quantum", 1)) => format!("{} broken by quantum algorithms", v("is", "are")),
        Some(("quantum_vulnerable", 1)) => format!("{} not post-quantum secure", v("is", "are")),
        Some(("pq_plausible", 1)) => format!("{} plausibly post-quantum", v("is", "are")),
        Some(("undermined", 1)) => format!("{} on an assumption that fails", v("rests", "rest")),
        Some(("grounded", 1)) => format!("{} on an assumption that holds", v("rests", "rest")),
        Some(("holds", 1)) => stands(kb, &atom.args()[0], true),
        Some(("fails", 1)) => stands(kb, &atom.args()[0], false),
        Some(("broken_classically", 1)) => format!("{} broken by classical algorithms", v("is", "are")),
        Some(("circumvented_by", 3)) => format!("a way around {} for “{}”: {}", n(0), d(1), d(2)),
        Some(("closed_under_reductions", 1)) => format!("{} closed under reductions", v("is", "are")),
        Some(("complement", 2)) if atom.args()[0] == atom.args()[1] => format!("{} is closed under complement", d(0)),
        Some(("complement", 2)) => format!("{} is the complement of {}", d(1), d(0)),
        Some(("falsifiable", 1)) => format!("{} falsifiable", v("is", "are")),
        Some(("non_falsifiable", 1)) => format!("{} not falsifiable", v("is", "are")),
        Some(("q_type", 1)) => format!("{} a q-type assumption", v("is", "are")),
        Some(("tagged", 2)) => format!("{} listed under {}", v("is", "are"), d(1).replace('_', "-")),
        Some(("quantum_adversary", 0)) => "adversaries have quantum computers".into(),
        Some(("random_self_reducible", 1)) => format!("{} random self-reducible", v("is", "are")),
        Some(("proximity_parameters", 1)) => format!("the parameters of {} rest on proximity gaps", n(0)),
        Some(("instantiates_ro_in_circuit", 1)) => format!("{} evaluates its random oracle inside a circuit", n(0)),
        _ => atom.pretty(),
    }
}

/// Whether a relation is one of two primitives, of which one can be a sort of
/// the other, as commitments that hide statistically are of commitments.
pub(crate) fn both_primitives(kb: &KnowledgeBase, args: &[Term]) -> bool {
    args.len() == 2 && args.iter().all(|t| is_primitive(kb, t))
}

fn is_primitive(kb: &KnowledgeBase, what: &Term) -> bool {
    matches!(what, Term::Sym(id) if kb.concept(id).is_some_and(|c| c.kind == Kind::Primitive))
}

/// The second argument of `homomorphic` in words: what of the messages can be
/// computed from their ciphertexts.
pub(crate) fn homomorphic(kind: &Term) -> &'static str {
    match kind.pretty().as_str() {
        "additive" => "additively homomorphic",
        "multiplicative" => "multiplicatively homomorphic",
        "full" => "fully homomorphic",
        "bounded" => "homomorphic for circuits of bounded depth",
        _ => "homomorphic",
    }
}

/// Whether a noun has no plural: "encryption", but not "one-way function".
fn is_mass(noun: &str) -> bool {
    ["encryption", "obfuscation", "computation", "iO", "agreement", "flipping", "retrieval", "transfer"]
        .iter()
        .any(|w| noun.ends_with(w))
}

/// A name cut into its noun and what follows it: "for NP", "(IND-CPA)".
fn split_noun(name: &str) -> (&str, &str) {
    let end = [" for ", " ("].iter().filter_map(|p| name.find(p)).min().unwrap_or(name.len());
    name.split_at(end)
}

/// Several of them: "One-way functions", "SNARKs", "NIZKs for NP"; a noun
/// without a plural stays as it is.
pub(crate) fn plural(kb: &KnowledgeBase, what: &Term) -> String {
    plural_of(&kb.display(what))
}

pub(crate) fn plural_of(name: &str) -> String {
    let (noun, rest) = split_noun(name);
    let ending = match noun {
        n if is_mass(n) || n.ends_with('s') => "",
        n if n.ends_with("sh") => "es",
        _ => "s",
    };
    format!("{noun}{ending}{rest}")
}

/// Whether something can be one of what a concept names: "a folding scheme",
/// and not "a key agreement".
pub(crate) fn is_one_of(kb: &KnowledgeBase, what: &Term) -> bool {
    let name = kb.display(what);
    let (noun, _) = split_noun(&name);
    !is_mass(noun) && !noun.ends_with('s')
}

/// `achieves(nova, folding)` as "Nova is a folding scheme".
fn instance(kb: &KnowledgeBase, what: &Term, of: &Term) -> String {
    let (name, many) = self::noun(kb, what);
    match (is_one_of(kb, of), many) {
        (true, true) => format!("{name} are {}", self::noun(kb, of).0),
        (true, false) => format!("{name} is {}", one_of(kb, of)),
        // "ElGamal encryption is public-key encryption."
        (false, _) if split_noun(&kb.display(of)).0.ends_with("encryption") => {
            format!("{name} {} {}", if many { "are" } else { "is" }, one_of(kb, of))
        }
        (false, _) => format!("{name} {} {}", if many { "achieve" } else { "achieves" }, one_of(kb, of)),
    }
}

/// One of what a concept names: "a folding scheme", "an interactive oracle
/// proof", and "key agreement", of which there is only one.
pub fn one_of(kb: &KnowledgeBase, what: &Term) -> String {
    let name = kb.display(what);
    let (noun, _) = split_noun(&name);
    let within = within_sentence(kb, what, name.clone());
    if is_mass(noun) || noun.ends_with('s') {
        return within;
    }
    let vowel = within.starts_with(['a', 'e', 'i', 'o', 'A', 'E', 'I', 'O']);
    format!("{} {within}", if vowel { "an" } else { "a" })
}

/// What is said of a concept that stands: primitives exist, problems are
/// hard, the rest holds. `true` for a subject in the plural.
enum Standing {
    Exists(bool),
    Hard,
    Holds,
}

fn standing(kb: &KnowledgeBase, what: &Term) -> Standing {
    let name = kb.display(what);
    let kind = if let Term::Sym(s) = what { kb.concept(s).map(|c| c.kind) } else { None };
    let (noun, _) = split_noun(&name);
    let says_it = ["assumption", "hypothesis", "hardness", "requires", "⊄", "security", "Sound", "PRG"];
    match kind {
        Some(Kind::Primitive) => Standing::Exists(!is_mass(noun)),
        Some(Kind::Assumption) if !says_it.iter().any(|w| name.contains(w)) => Standing::Hard,
        _ => Standing::Holds,
    }
}

/// `holds(owf)` as "one-way functions exist", `fails(lwe)` as "learning with
/// errors is easy".
fn stands(kb: &KnowledgeBase, what: &Term, yes: bool) -> String {
    let (name, many) = noun(kb, what);
    let word = match (standing(kb, what), yes) {
        (Standing::Exists(true), true) => "exist",
        (Standing::Exists(true), false) => "do not exist",
        (Standing::Exists(false), true) => "exists",
        (Standing::Exists(false), false) => "does not exist",
        (Standing::Hard, true) => return format!("{name} {} hard", if many { "are" } else { "is" }),
        (Standing::Hard, false) => return format!("{name} {} easy", if many { "are" } else { "is" }),
        // "NP ⊄ ioBPP" says all of it.
        (Standing::Holds, true) if name.contains('⊄') || name.contains(" requires ") => return name,
        (Standing::Holds, true) => "holds",
        (Standing::Holds, false) => "fails",
    };
    format!("{name} {word}")
}

/// The same as a question: "Do one-way functions exist?".
pub(crate) fn asks_whether_it_stands(kb: &KnowledgeBase, what: &Term, yes: bool) -> String {
    let (name, many) = noun(kb, what);
    match standing(kb, what) {
        Standing::Exists(_) => {
            format!("{} {name}{} exist?", if many { "Do" } else { "Does" }, if yes { "" } else { " not" })
        }
        Standing::Hard => {
            format!("{} {name} {}?", if many { "Are" } else { "Is" }, if yes { "hard" } else { "easy" })
        }
        Standing::Holds => format!("Does {name} {}?", if yes { "hold" } else { "fail" }),
    }
}

/// A concept's name as it is written within a sentence: "one-way function",
/// "PLONK", "the Pedersen commitment" without the article.
pub fn name_within(kb: &KnowledgeBase, what: &Term) -> String {
    within_sentence(kb, what, kb.display(what))
}

/// A name as it is written within a sentence, where it is no title: "one-way
/// function", and as before "PLONK".
fn within_sentence(kb: &KnowledgeBase, what: &Term, name: String) -> String {
    let kind = if let Term::Sym(s) = what { kb.concept(s).map(|c| c.kind) } else { None };
    // Constructions, tools and worlds have names of their own.
    let own = [Kind::Construction, Kind::Protocol, Kind::Tool, Kind::World, Kind::Class, Kind::Question];
    // Some of them are called by common words: "textbook RSA".
    let words = ["Textbook ", "One-time ", "Encrypt-then-"];
    let common = kind.is_some_and(|k| !own.contains(&k)) || words.iter().any(|w| name.starts_with(w));
    let (first, rest) = name.split_at(name.find([' ', '-']).unwrap_or(name.len()));
    let ordinary = first.chars().count() > 1 && first.chars().skip(1).all(char::is_lowercase) && first != "Boolean";
    // "Goldreich-Levin theorem"
    let people = rest.starts_with('-') && rest.chars().nth(1).is_some_and(char::is_uppercase);
    match name.chars().next() {
        Some(c) if common && ordinary && !people => c.to_lowercase().chain(name.chars().skip(1)).collect(),
        _ => name,
    }
}

/// A sentence that begins with a capital letter, unless it begins with a
/// symbol: "q-DLOG weakens as q grows", "zkSNARKs exist".
pub fn sentence(text: &str) -> String {
    let first = text.split(' ').next().unwrap_or("");
    let symbol = first.chars().nth(1) == Some('-') || first.chars().skip(1).any(char::is_uppercase);
    if symbol {
        return text.into();
    }
    let mut chars = text.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// A concept as it is spoken of within a sentence, and whether it takes a
/// verb in the plural: "one-way functions", "learning with errors", "PLONK".
pub fn noun(kb: &KnowledgeBase, what: &Term) -> (String, bool) {
    let kind = if let Term::Sym(s) = what { kb.concept(s).map(|c| c.kind) } else { None };
    let name = if kind == Some(Kind::Primitive) { plural(kb, what) } else { kb.display(what) };
    let (head, _) = split_noun(&name);
    let last = head.rsplit(' ').next().unwrap_or("");
    let many = match kind {
        Some(Kind::Primitive) => !is_mass(head),
        // Not "learning with errors", and no name that happens to end so.
        _ => ["problems", "signatures", "arguments", "proofs", "Bulletproofs", "STARKs", "models", "gaps", "bounds"]
            .contains(&last),
    };
    let the =
        ["assumption", "hypothesis", "barrier", "lemma", "theorem", "transform", "protocol", "prover", "construction"]
            .contains(&last)
            || kind == Some(Kind::Model) && last == "model"
            || kind == Some(Kind::Construction) && ["pad", "commitment"].contains(&last) && !name.contains("'s ");
    let name = within_sentence(kb, what, name.clone());
    match last {
        _ if the => (format!("the {name}"), many),
        "oracle" => (format!("a {name}"), many),
        _ => (name, many),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reason::parse_hypotheses;

    #[test]
    fn every_fact_that_cites_a_paper_is_put_in_words() {
        let kb = KnowledgeBase::load().unwrap();
        for f in kb.theory().facts().iter().filter(|f| !f.meta.cite.is_empty()) {
            assert_ne!(render_fact(&kb, &f.atom), f.atom.pretty(), "no wording for this predicate");
        }
        let say = |atom: &str| render_fact(&kb, &parse_hypotheses(&[atom.into()]).unwrap()[0]);
        assert_eq!(say("holds(owf)"), "One-way functions exist");
        assert_eq!(say("holds(pke)"), "Public-key encryption (IND-CPA) exists");
        assert_eq!(say("holds(zk_snark)"), "zkSNARKs exist");
        assert_eq!(say("holds(worst_case_lattice)"), "Worst-case lattice problems are hard");
        assert_eq!(say("broken_by_quantum(q_dlog)"), "q-DLOG is broken by quantum algorithms");
        assert_eq!(say("based_on(schnorr, dl)"), "Schnorr identification and signatures rely on discrete logarithm");
        assert_eq!(
            clause(&kb, &parse_hypotheses(&["holds(eth)".into()]).unwrap()[0]),
            "the exponential time hypothesis holds"
        );
        assert_eq!(say("fails(nizk_np)"), "NIZKs for NP do not exist");
        assert_eq!(say("holds(lwe)"), "Learning with errors is hard");
        assert_eq!(say("holds(eth)"), "The exponential time hypothesis holds");
        assert_eq!(say("achieves(kzg, pcs)"), "The KZG polynomial commitment is a polynomial commitment scheme");
        assert_eq!(say("achieves(bls_signature, signature)"), "BLS signatures are digital signatures (EUF-CMA)");
        assert_eq!(say("deterministic(textbook_rsa)"), "Textbook RSA is deterministic");
        assert_eq!(say("malleable(one_time_pad)"), "The one-time pad is malleable");
        assert_eq!(
            say("lacks(commitment_sh, commitment_sb)"),
            "Statistically hiding commitments are never statistically binding commitments"
        );
        assert_eq!(say("achieves(nova, ivc)"), "Nova achieves incrementally verifiable computation");
        assert_eq!(say("proved_in(nova, rom)"), "Nova is proven secure in the random oracle model");
        assert_eq!(say("achieves(fri, iop)"), "FRI is an interactive oracle proof");
        assert_eq!(
            say("bb_separated(owf, pke)"),
            "No black-box construction of public-key encryption (IND-CPA) from one-way functions"
        );
    }

    #[test]
    fn complexity_map_collapses_under_hypotheses() {
        let kb = KnowledgeBase::load().unwrap();
        let base = complexity_map(&kb, kb.base(), None);
        assert!(base.collapses.is_empty());
        assert!(base.contradictions.is_empty());
        // IP = PSPACE = QIP and MIP = NEXP are theorems.
        assert!(base.equalities.iter().any(|g| g.contains(&"ip".into()) && g.contains(&"pspace".into())));
        assert!(base.equalities.iter().any(|g| g.contains(&"mip".into()) && g.contains(&"nexp".into())));
        assert!(base.graph.edges.iter().any(|e| e.kind == EdgeKind::Proper));

        let hyps = parse_hypotheses(&["subset(np, p)".into()]).unwrap();
        let m = kb.model_with(&hyps).unwrap();
        let cm = complexity_map(&kb, &m, None);
        assert!(cm.collapses.iter().any(|g| g.contains(&"p".into()) && g.contains(&"ph".into())));

        let hyps = parse_hypotheses(&["subset(exp, p)".into()]).unwrap();
        let m = kb.model_with(&hyps).unwrap();
        let cm = complexity_map(&kb, &m, None);
        assert!(!cm.contradictions.is_empty(), "EXP ⊆ P contradicts the time hierarchy");
    }

    #[test]
    fn worlds_under_profiles() {
        let kb = KnowledgeBase::load().unwrap();
        let base = worlds(&kb, kb.base());
        assert!(base.iter().all(|w| w.excluded.is_none()));
        let hyps = parse_hypotheses(&kb.profiles()["standard"].hypotheses).unwrap();
        let m = kb.model_with(&hyps).unwrap();
        let ws = worlds(&kb, &m);
        let excluded: Vec<&str> = ws.iter().filter(|w| w.excluded.is_some()).map(|w| w.id.as_str()).collect();
        assert_eq!(excluded, vec!["algorithmica", "heuristica", "pessiland", "minicrypt"]);
        assert!(ws.iter().find(|w| w.id == "cryptomania").unwrap().at_least.is_some());
    }

    #[test]
    fn crypto_map_has_separations_and_joint_nodes() {
        let kb = KnowledgeBase::load().unwrap();
        let g = crypto_map(&kb, kb.base());
        assert!(g.edges.iter().any(|e| e.kind == EdgeKind::Separation && e.from == "owp" && e.to == "key_agreement"));
        assert!(g.nodes.iter().any(|n| n.kind == "joint"));
    }
}
