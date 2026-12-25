//! What the knowledge base says about one concept, arranged to be read: a
//! few words on what it is like, then the concepts it is related to, one
//! relation at a time.

use std::collections::HashMap;

use kurt_kernel::{Fact, Term};
use kurt_logic::Origin;
use serde::Serialize;

use crate::maps::{homomorphic, noun, render_fact, sentence};
use crate::{Concept, Kind, KnowledgeBase, Reference, System, nl};

/// The card of a concept.
#[derive(Clone, Debug, Serialize)]
pub struct Card {
    pub concept: Concept,
    /// `kurt://concept/<ID>`, if it has an ID.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uri: Option<String>,
    /// Where it is found in other systems.
    pub elsewhere: Elsewhere,
    pub references: Vec<Reference>,
    pub traits: Vec<Trait>,
    pub aspects: Vec<Aspect>,
}

/// Where a concept is found in other systems.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Elsewhere {
    /// The same concept.
    pub same: Vec<Place>,
    /// Entries near it but not the same, each group with how it differs.
    pub near: Vec<NearPlaces>,
}

impl Elsewhere {
    pub fn is_empty(&self) -> bool {
        self.same.is_empty() && self.near.is_empty()
    }
}

/// An entry of another system.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Place {
    pub system: System,
    /// The system's name: "Math 2.0".
    pub name: &'static str,
    pub id: String,
    pub url: String,
}

/// The entries of one thing near a concept, and how it differs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct NearPlaces {
    pub places: Vec<Place>,
    pub note: String,
}

/// Where `c` is found in other systems.
pub fn elsewhere(c: &Concept) -> Elsewhere {
    let places = |ids: &std::collections::BTreeMap<System, String>| {
        ids.iter()
            .map(|(&system, id)| Place { system, name: system.name(), id: id.clone(), url: system.url(id) })
            .collect::<Vec<_>>()
    };
    Elsewhere {
        same: places(&c.same_as),
        near: c.close_to.iter().map(|n| NearPlaces { places: places(&n.ids), note: n.note.clone() }).collect(),
    }
}

/// What a concept is like, in a word or two: "falsifiable".
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Trait {
    pub text: String,
    /// Whether that is welcome (`ok`), not (`bad`), or neither (`none`).
    pub cls: &'static str,
    pub cite: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// The concepts that stand in one relation to it, or what takes a sentence
/// to say.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Aspect {
    pub heading: String,
    /// Those the knowledge base states, then those that follow.
    pub items: Vec<Entry>,
    pub lines: Vec<Remark>,
    /// How many more there are, and the question that has them all for an
    /// answer.
    pub more: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub question: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Entry {
    pub id: String,
    pub name: String,
    /// Empty for what is derived.
    pub cite: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Remark {
    pub text: String,
    pub cite: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// How many concepts are shown of one relation, and how many it takes for
/// those that are derived to be left out.
const SHOWN: usize = 9;
const ENOUGH: usize = 6;

/// One part of the card.
enum Part {
    /// A relation, read from the side of the concept.
    Relation {
        heading: &'static str,
        /// The predicates that state it, and those of what is derived.
        stated: &'static [&'static str],
        derived: &'static [&'static str],
        /// The place of the concept among the arguments.
        at: usize,
    },
    /// Facts that take a sentence each.
    Lines { heading: &'static str, of: fn(&KnowledgeBase, &Term) -> Vec<Remark> },
}

const fn relation(
    heading: &'static str,
    stated: &'static [&'static str],
    derived: &'static [&'static str],
    at: usize,
) -> Part {
    Part::Relation { heading, stated, derived, at }
}

/// A relation that is asked for by the name it is stated with.
const fn plain(heading: &'static str, name: &'static [&'static str], at: usize) -> Part {
    relation(heading, name, name, at)
}

const GIVES: &[&str] = &["implies_bb", "implies"];
const PARTS: &[&str] = &["based_on", "relies_on", "uses"];
const RESTS: &[&str] = &["relies_on", "depends_on"];

/// In the order of the card.
const CARD: &[Part] = &[
    relation("Equivalent to", &[], &["equivalent", "notion_equivalent"], 0),
    relation("Equal to", &[], &["equal"], 0),
    relation("Yields", GIVES, &["implies"], 0),
    Part::Lines { heading: "Yields together with others", of: together },
    relation("Follows from", GIVES, &["implies"], 1),
    Part::Lines { heading: "Follows from several together", of: from_several },
    relation("Achieves", &["achieves", "has_notion"], &["achieves"], 0),
    plain("Does not achieve", &["lacks"], 0),
    plain("Known constructions", &["achieves"], 1),
    plain("Achieved by", &["has_notion"], 1),
    plain("Known not to achieve it", &["lacks"], 1),
    relation("Rests on", PARTS, RESTS, 0),
    relation("What rests on it", PARTS, RESTS, 1),
    plain("Proven secure in", &["proved_in"], 0),
    plain("Proven secure in it", &["proved_in"], 1),
    plain("Implies", &["notion_implies"], 0),
    plain("Implied by", &["notion_implies"], 1),
    plain("Does not imply", &["notion_separated"], 0),
    plain("Not implied by", &["notion_separated"], 1),
    plain("Lies in", &["subset", "member"], 0),
    plain("Contains", &["subset"], 1),
    plain("Does not lie in", &["not_subset"], 0),
    plain("Does not contain", &["not_subset"], 1),
    plain("Complement", &["complement"], 0),
    plain("Problems in it", &["member"], 1),
    plain("Complete problems", &["complete"], 1),
    plain("Complete for", &["complete"], 0),
    plain("No black-box construction gives", &["bb_separated"], 0),
    plain("No black-box construction from", &["bb_separated"], 1),
    plain("Open questions", &["concerns"], 1),
    plain("About", &["concerns"], 0),
    plain("In the way of an answer", &["barrier"], 1),
    plain("Stands in the way of", &["barrier"], 0),
    Part::Lines { heading: "Ways around it", of: ways_around },
    plain("Post-quantum alternatives", &["pq_alternative"], 0),
    plain("A post-quantum alternative to", &["pq_alternative"], 1),
    plain("Formalised in", &["formalized"], 0),
    plain("Formalised in it", &["formalized"], 1),
    Part::Lines { heading: "Also", of: rest },
];

/// What one thing is like, in words, and whether that is welcome.
fn quality(predicate: &str) -> Option<(&'static str, &'static str)> {
    Some(match predicate {
        "pq_plausible" => ("plausibly post-quantum", "ok"),
        "quantum_vulnerable" => ("not post-quantum secure", "bad"),
        "broken_by_quantum" => ("broken by quantum algorithms", "bad"),
        "broken_classically" => ("broken", "bad"),
        "undermined" => ("rests on an assumption that fails", "bad"),
        "grounded" => ("rests on an assumption that holds", "ok"),
        "falsifiable" => ("falsifiable", "none"),
        "non_falsifiable" => ("not falsifiable", "none"),
        "malleable" => ("malleable", "none"),
        "deterministic" => ("deterministic", "none"),
        "q_type" => ("q-type", "none"),
        "random_self_reducible" => ("random self-reducible", "none"),
        "closed_under_reductions" => ("closed under reductions", "none"),
        "proximity_parameters" => ("parameters rest on proximity gaps", "none"),
        "instantiates_ro_in_circuit" => ("evaluates its random oracle in a circuit", "none"),
        _ => return None,
    })
}

/// Everything the knowledge base says about a concept without hypotheses.
pub fn card(kb: &KnowledgeBase, id: &str) -> Option<Card> {
    let concept = kb.concept(id)?.clone();
    let references = concept.refs.iter().filter_map(|r| kb.reference(r).cloned()).collect();
    let me = Term::sym(id);
    let aspects = CARD.iter().filter_map(|p| aspect(kb, &me, p)).collect();
    let (uri, elsewhere) = (concept.uri(), elsewhere(&concept));
    Some(Card { concept, uri, elsewhere, references, traits: traits(kb, &me), aspects })
}

fn traits(kb: &KnowledgeBase, me: &Term) -> Vec<Trait> {
    let mut out: Vec<Trait> = Vec::new();
    for e in kb.base().entries() {
        let said = match (e.atom.functor(), e.atom.args()) {
            (Some((p, 1)), [x]) if x == me => quality(p).map(|(text, cls)| (text.to_string(), cls)),
            (Some(("setup", 2)), [x, kind]) if x == me => {
                Some((format!("{} setup", kb.display(kind).replace('_', "-")), "none"))
            }
            (Some(("homomorphic", 2)), [x, kind]) if x == me => Some((homomorphic(kind).to_string(), "none")),
            (Some(("complement", 2)), [x, y]) if x == me && y == me => {
                Some(("closed under complement".to_string(), "none"))
            }
            _ => None,
        };
        let Some((text, cls)) = said else { continue };
        let meta = match &e.origin {
            Origin::Axiom(i) => Some(&kb.theory().facts()[*i].meta),
            _ => None,
        };
        let cite = meta.map(|m| m.cite.clone()).unwrap_or_default();
        out.push(Trait { text, cls, cite, note: meta.and_then(|m| m.note.clone()) });
    }
    out.sort_by_key(|t| ["ok", "bad", "none"].iter().position(|c| *c == t.cls));
    out
}

// ------------------------------------------------------------- sentences

/// "A, B and C".
pub(crate) fn list(parts: &[String]) -> String {
    match parts.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => parts.concat(),
    }
}

fn joint(kb: &KnowledgeBase) -> impl Iterator<Item = (&[Term], &Term, &Fact)> {
    kb.theory().facts().iter().filter_map(|f| match (f.atom.functor(), f.atom.args()) {
        (Some(("joint_implies", 2)), [from, to]) => Some((from.args(), to, f)),
        _ => None,
    })
}

/// "With one-way functions: public-key encryption (IND-CPA), …": what it
/// gives with the same others is told in one line.
fn together(kb: &KnowledgeBase, me: &Term) -> Vec<Remark> {
    let mut groups: Vec<(Vec<&Term>, Vec<&Term>, Remark)> = Vec::new();
    for (from, to, f) in joint(kb).filter(|(from, ..)| from.contains(me)) {
        let others: Vec<&Term> = from.iter().filter(|a| *a != me).collect();
        match groups.iter_mut().find(|(o, ..)| *o == others) {
            Some((_, gives, r)) => {
                gives.push(to);
                r.cite.extend(f.meta.cite.iter().filter(|c| !r.cite.contains(c)).cloned().collect::<Vec<_>>());
                r.note = None;
            }
            None => {
                let remark = Remark { text: String::new(), cite: f.meta.cite.clone(), note: f.meta.note.clone() };
                groups.push((others, vec![to], remark));
            }
        }
    }
    let nouns = |ts: &[&Term]| list(&ts.iter().map(|t| noun(kb, t).0).collect::<Vec<_>>());
    let line = |(others, gives, r): (Vec<&Term>, Vec<&Term>, Remark)| Remark {
        text: format!("With {}: {}", nouns(&others), nouns(&gives)),
        ..r
    };
    groups.into_iter().map(line).collect()
}

fn from_several(kb: &KnowledgeBase, me: &Term) -> Vec<Remark> {
    let line = |(from, _, f): (&[Term], &Term, &Fact)| {
        let nouns: Vec<String> = from.iter().map(|t| noun(kb, t).0).collect();
        Remark { text: sentence(&list(&nouns)), cite: f.meta.cite.clone(), note: f.meta.note.clone() }
    };
    joint(kb).filter(|(_, to, _)| *to == me).map(line).collect()
}

/// How a barrier was got around, for the barrier and for the question.
fn ways_around(kb: &KnowledgeBase, me: &Term) -> Vec<Remark> {
    let line = |f: &Fact| {
        let (Some(("circumvented_by", 3)), [barrier, question, how]) = (f.atom.functor(), f.atom.args()) else {
            return None;
        };
        let where_ = if barrier == me { question } else { barrier };
        (barrier == me || question == me).then(|| Remark {
            text: format!("{}: {}", kb.display(where_), kb.display(how)),
            cite: f.meta.cite.clone(),
            note: f.meta.note.clone(),
        })
    };
    kb.theory().facts().iter().filter_map(line).collect()
}

/// Stated facts of a form that has no place on the card.
fn rest(kb: &KnowledgeBase, me: &Term) -> Vec<Remark> {
    // Said by the name, the subtitle and the traits, or in the lines above.
    const TOLD: [&str; 9] =
        ["kind", "tagged", "in_world", "holds", "fails", "setup", "homomorphic", "joint_implies", "circumvented_by"];
    let told = |p: &str| {
        TOLD.contains(&p)
            || quality(p).is_some()
            || CARD.iter().any(|part| matches!(part, Part::Relation { stated, .. } if stated.contains(&p)))
    };
    let facts = kb.theory().facts().iter();
    facts
        .filter(|f| f.atom.functor().is_some_and(|(p, _)| !told(p)) && f.atom.args().contains(me))
        .map(|f| Remark { text: render_fact(kb, &f.atom), cite: f.meta.cite.clone(), note: f.meta.note.clone() })
        .collect()
}

// ------------------------------------------------------------- relations

fn aspect(kb: &KnowledgeBase, me: &Term, part: &Part) -> Option<Aspect> {
    let (heading, stated, derived, at) = match part {
        Part::Lines { heading, of } => {
            let lines = of(kb, me);
            let some = !lines.is_empty();
            return some.then(|| Aspect {
                heading: heading.to_string(),
                items: Vec::new(),
                lines,
                more: 0,
                question: None,
            });
        }
        Part::Relation { heading, stated, derived, at } => (heading, *stated, *derived, *at),
    };
    let other = |t: &Term, predicates: &[&str]| {
        let (p, 2) = t.functor()? else { return None };
        let (mine, its) = (&t.args()[at], &t.args()[1 - at]);
        (predicates.contains(&p) && mine == me && its != me).then(|| its.clone())
    };
    let mut items: Vec<Entry> = Vec::new();
    for f in kb.theory().facts() {
        let Some(t) = other(&f.atom, stated) else { continue };
        let id = t.pretty();
        match items.iter_mut().find(|i| i.id == id) {
            Some(i) => {
                let more: Vec<String> = f.meta.cite.iter().filter(|c| !i.cite.contains(c)).cloned().collect();
                i.cite.extend(more);
            }
            None => {
                items.push(Entry { id, name: kb.display(&t), cite: f.meta.cite.clone(), note: f.meta.note.clone() })
            }
        }
    }
    let mut follow: Vec<Entry> = Vec::new();
    for e in kb.base().entries() {
        let Some(t) = other(&e.atom, derived) else { continue };
        let id = t.pretty();
        if !items.iter().chain(&follow).any(|i| i.id == id) {
            follow.push(Entry { id, name: kb.display(&t), cite: Vec::new(), note: None });
        }
    }
    let total = items.len() + follow.len();
    if total == 0 {
        return None;
    }
    // In the order of the textbook, that of the concept files. Of what gives
    // something, the assumptions come first; else the primitives do.
    let order: HashMap<&str, usize> = kb.concepts().iter().enumerate().map(|(i, c)| (c.id.as_str(), i)).collect();
    let first = if derived == ["implies"] && at == 1 { Kind::Assumption } else { Kind::Primitive };
    let later = |e: &Entry| kb.concept(&e.id).map(|c| c.kind) != Some(first);
    items.sort_by_key(later);
    follow.sort_by_key(|e| (later(e), order.get(e.id.as_str()).copied().unwrap_or(usize::MAX)));
    items.truncate(SHOWN);
    let room = if total <= SHOWN { SHOWN } else { ENOUGH };
    follow.truncate(room.saturating_sub(items.len()));
    items.extend(follow);
    let more = total - items.len();
    let question = if more > 0 { question(kb, me, derived, at) } else { None };
    Some(Aspect { heading: heading.to_string(), items, lines: Vec::new(), more, question })
}

/// The question that has all concepts of the relation for an answer: in
/// words if they are read back as meant, else as a query.
fn question(kb: &KnowledgeBase, me: &Term, predicates: &[&str], at: usize) -> Option<String> {
    let goal = |p: &str| {
        let mut args = vec![Term::var("X"); 2];
        args[at] = me.clone();
        Term::app(p, args)
    };
    let answered = |g: &Term| {
        kb.base().entries().iter().any(|e| e.atom.functor() == g.functor() && e.atom.args().get(at) == Some(me))
    };
    let goal = predicates.iter().map(|p| goal(p)).find(answered)?;
    let words = nl::question_of(kb, std::slice::from_ref(&goal));
    let read = nl::interpret(kb, &words);
    let meant = read.hypotheses.is_empty()
        && read.query.and_then(|q| kurt_logic::parse_query(&q).ok()).is_some_and(|goals| match goals.as_slice() {
            [g] => g.functor() == goal.functor() && g.args()[at] == *me && matches!(g.args()[1 - at], Term::Var(_)),
            _ => false,
        });
    Some(if meant { words } else { goal.pretty() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find<'a>(c: &'a Card, heading: &str) -> &'a Aspect {
        c.aspects.iter().find(|a| a.heading == heading).unwrap_or_else(|| panic!("no {heading}: {:?}", c.aspects))
    }

    fn names(a: &Aspect) -> Vec<&str> {
        a.items.iter().map(|i| i.id.as_str()).collect()
    }

    #[test]
    fn a_card_is_read_from_the_side_of_its_concept() {
        let kb = KnowledgeBase::load().unwrap();
        let owf = card(&kb, "owf").unwrap();
        assert!(names(find(&owf, "Equivalent to")).starts_with(&["prg"]), "{:?}", find(&owf, "Equivalent to"));
        let yields = find(&owf, "Yields");
        let prg = yields.items.iter().find(|i| i.id == "prg").unwrap();
        assert_eq!(prg.cite, ["HILL99"]);
        assert_eq!(yields.question.as_deref(), Some("What do one-way functions yield?"));
        assert!(yields.more > 0);
        let not = find(&owf, "No black-box construction gives");
        assert_eq!((not.items[0].id.as_str(), not.items[0].cite.is_empty()), ("owp", false));
        assert_eq!(
            find(&owf, "Yields together with others").lines[0].text,
            "With indistinguishability obfuscation: public-key encryption (IND-CPA), CCA-secure public-key encryption, \
             NIZKs for NP, injective trapdoor functions and oblivious transfer"
        );

        let kzg = card(&kb, "kzg").unwrap();
        assert_eq!(names(find(&kzg, "Rests on")), ["q_sdh"]);
        assert_eq!(names(find(&kzg, "What rests on it")), ["plonk", "marlin", "caulk"]);
        let traits: Vec<(&str, &str)> = kzg.traits.iter().map(|t| (t.text.as_str(), t.cls)).collect();
        assert_eq!(
            traits,
            [("not post-quantum secure", "bad"), ("additively homomorphic", "none"), ("universal setup", "none")]
        );
        // What it rests on in the end is told as well, without a citation.
        let plonk = card(&kb, "plonk").unwrap();
        assert_eq!(names(find(&plonk, "Rests on")), ["kzg", "q_sdh"]);

        let sat = card(&kb, "sat").unwrap();
        assert_eq!(names(find(&sat, "Complete for")), ["np"]);
        assert_eq!(find(&sat, "Lies in").question.as_deref(), Some("Which classes contain Boolean satisfiability?"));
        assert!(card(&kb, "nothing").is_none());
    }

    #[test]
    fn every_card_says_something_and_asks_for_the_rest() {
        let kb = KnowledgeBase::load().unwrap();
        let (mut queries, mut silent) = (Vec::new(), Vec::new());
        for c in kb.concepts() {
            let card = card(&kb, &c.id).unwrap();
            if card.aspects.is_empty() && card.traits.is_empty() {
                silent.push(c.id.clone());
            }
            for a in &card.aspects {
                assert!(a.items.len() <= SHOWN && a.items.is_empty() != a.lines.is_empty(), "{}: {a:?}", c.id);
                assert_eq!(a.question.is_some(), a.more > 0, "{}: {a:?}", c.id);
                queries.extend(a.question.iter().filter(|q| q.contains('(') && q.ends_with(')')).cloned());
            }
        }
        assert!(queries.is_empty(), "asked in no words: {queries:?}");
        println!("{} of {} say nothing: {silent:?}", silent.len(), kb.concepts().len());
    }
}
