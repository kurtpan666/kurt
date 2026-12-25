//! Integrity checks for the knowledge base.
//!
//! The most important one is consistency: the saturated base model must not
//! derive any `inconsistent*` atom. Others catch dangling citations, typos in
//! concept ids, missing advice templates and ambiguous aliases, and keep the
//! promises of concept IDs: every concept has one, written rightly and
//! registered, none is moved to another concept or given again, and an entry
//! of another system is the same as one concept at most.

use std::collections::{BTreeSet, HashMap};

use kurt_kernel::Term;
use serde::Serialize;

use crate::reason::{parse_hypotheses, prove};
use crate::{KnowledgeBase, System, ids, register};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Error,
    Warning,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LintIssue {
    pub level: Level,
    pub location: String,
    pub message: String,
}

/// Argument positions that must name concepts, per predicate.
const CONCEPT_ARGS: &[(&str, &[usize])] = &[
    ("implies_bb", &[0, 1]),
    ("implies", &[0, 1]),
    ("bb_separated", &[0, 1]),
    ("joint_implies", &[1]),
    ("subset", &[0, 1]),
    ("not_subset", &[0, 1]),
    ("complement", &[0, 1]),
    ("member", &[0, 1]),
    ("complete", &[0, 1]),
    ("closed_under_reductions", &[0]),
    ("achieves", &[0, 1]),
    ("based_on", &[0, 1]),
    ("relies_on", &[0, 1]),
    ("uses", &[0, 1]),
    ("proved_in", &[0, 1]),
    ("setup", &[0]),
    ("pq_plausible", &[0]),
    ("pq_alternative", &[0, 1]),
    ("formalized", &[0, 1]),
    ("barrier", &[0, 1]),
    ("circumvented_by", &[0, 1]),
    ("random_self_reducible", &[0]),
    ("non_falsifiable", &[0]),
    ("falsifiable", &[0]),
    ("q_type", &[0]),
    ("broken_by_quantum", &[0]),
    ("broken_classically", &[0]),
    ("instantiates_ro_in_circuit", &[0]),
    ("proximity_parameters", &[0]),
    ("notion_implies", &[0, 1]),
    ("notion_separated", &[0, 1]),
    ("concerns", &[0, 1]),
    ("has_notion", &[0, 1]),
    ("lacks", &[0, 1]),
    ("homomorphic", &[0]),
    ("is_homomorphic", &[0]),
    ("malleable", &[0]),
    ("deterministic", &[0]),
];

pub fn lint(kb: &KnowledgeBase) -> Vec<LintIssue> {
    let mut out = Vec::new();
    let mut err = |location: String, message: String| out.push(LintIssue { level: Level::Error, location, message });
    let th = kb.theory();

    // Citations.
    for f in th.facts() {
        for c in &f.meta.cite {
            if kb.reference(c).is_none() {
                err(src(&f.meta.source), format!("fact `{}` cites unknown reference `{c}`", f.id));
            }
        }
    }
    for r in th.rules() {
        for c in &r.meta.cite {
            if kb.reference(c).is_none() {
                err(src(&r.meta.source), format!("rule `{}` cites unknown reference `{c}`", r.id));
            }
        }
    }
    for c in kb.concepts() {
        for r in &c.refs {
            if kb.reference(r).is_none() {
                err(c.source.clone(), format!("concept `{}` cites unknown reference `{r}`", c.id));
            }
        }
        if let Some(rf) = &c.refines {
            for id in [&rf.base, &rf.notion] {
                if kb.concept(id).is_none() {
                    err(c.source.clone(), format!("concept `{}` refines unknown concept `{id}`", c.id));
                }
            }
        }
    }
    for (k, a) in kb.advice_templates() {
        for r in &a.refs {
            if kb.reference(r).is_none() {
                err("kb/advice.toml".into(), format!("advice `{k}` cites unknown reference `{r}`"));
            }
        }
    }

    // Concept ids in argument positions.
    for f in th.facts() {
        let Some((pred, _)) = f.atom.functor() else { continue };
        let Some((_, positions)) = CONCEPT_ARGS.iter().find(|(p, _)| *p == pred) else {
            continue;
        };
        let args = f.atom.args();
        let mut check = |t: &Term| {
            if let Term::Sym(s) = t
                && kb.concept(s).is_none()
            {
                err(src(&f.meta.source), format!("`{}`: unknown concept `{s}`", f.atom.pretty()));
            }
        };
        for &i in positions.iter() {
            if let Some(a) = args.get(i) {
                check(a);
            }
        }
        if pred == "joint_implies"
            && let Some(Term::App(_, parts)) = args.first()
        {
            parts.iter().for_each(&mut check);
        }
    }

    // Advice templates for every advise(...) head.
    let mut keys = BTreeSet::new();
    for r in th.rules() {
        if let Some(("advise", 1)) = r.head.functor()
            && let Some((k, _)) = r.head.args()[0].functor()
        {
            keys.insert(k.to_string());
        }
    }
    for k in keys {
        if !kb.advice_templates().contains_key(&k) {
            err("kb/advice.toml".into(), format!("no advice template for `{k}`"));
        }
    }

    // Profiles parse.
    for (id, p) in kb.profiles() {
        if let Err(e) = parse_hypotheses(&p.hypotheses) {
            err("kb/profiles.toml".into(), format!("profile `{id}`: {e}"));
        }
    }

    // Consistency of the base theory.
    for f in kb.base().contradictions() {
        let proof = prove(kb, kb.base(), f);
        err("kb".into(), format!("the knowledge base derives `{}`:\n{}", proof.pretty, proof.text));
    }

    for c in kb.alias_clashes() {
        out.push(LintIssue {
            level: Level::Warning,
            location: "kb/concepts".into(),
            message: format!("alias `{}` is shared by {}", c.alias, c.concepts.join(", ")),
        });
    }
    concept_ids(kb, &mut out);
    out
}

/// What may be wrong with concept IDs, former symbols, entries of other
/// systems and the register. A concept without an ID is told a fresh one.
fn concept_ids(kb: &KnowledgeBase, out: &mut Vec<LintIssue>) {
    let mut say = |level: Level, location: &str, message: String| {
        out.push(LintIssue { level, location: location.to_string(), message })
    };
    let reg = kb.register();
    let mut proposed: BTreeSet<String> = BTreeSet::new();
    let mut fresh = |own: bool| {
        let id = ids::mint(own, |id| kb.uid_taken(id) || proposed.contains(id));
        proposed.insert(id.clone());
        id
    };
    let mut same: HashMap<(System, String), &str> = HashMap::new();
    for c in kb.concepts() {
        // Kurt's own concepts, or someone's of their own.
        let kurts = c.source.starts_with("kb/");
        let at = c.source.as_str();
        let name = &c.id;
        match &c.uid {
            None if kurts => say(
                Level::Error,
                at,
                format!(
                    "concept `{name}` has no ID: give it `uid = \"{}\"` and register it in kb/ids.toml",
                    fresh(false)
                ),
            ),
            None => say(
                Level::Warning,
                at,
                format!(
                    "concept `{name}` has no ID: give it `uid = \"{}\"` (or another from `kurt kb mint`), so that \
                     it can be cited and linked to",
                    fresh(true)
                ),
            ),
            Some(uid) => match ids::normalize(uid) {
                Err(e) => say(Level::Error, at, format!("concept `{name}`: `{uid}` is not a concept ID: {e}")),
                Ok(canon) if &canon != uid => {
                    say(Level::Error, at, format!("concept `{name}`: write its ID `{canon}`, as IDs are written"))
                }
                Ok(_) => {
                    let own = ids::is_own(uid);
                    if kurts && own {
                        say(
                            Level::Error,
                            at,
                            format!(
                                "concept `{name}`: IDs that begin with 0 are for concepts of one's own; give it `{}`",
                                fresh(false)
                            ),
                        );
                    } else if !kurts && !own {
                        say(
                            Level::Error,
                            at,
                            format!(
                                "concept `{name}`: IDs that begin with 1 to 9 are Kurt's, and yours begin with 0; give \
                                 it `{}` (or another from `kurt kb mint`)",
                                fresh(true)
                            ),
                        );
                    } else if !ids::readable(uid) {
                        say(
                            if kurts { Level::Error } else { Level::Warning },
                            at,
                            format!(
                                "concept `{name}`: `{uid}` is not an ID Kurt would give (it reads as a number or a \
                                 code, or has a 0 next to a Z); give it `{}`",
                                fresh(own)
                            ),
                        );
                    }
                    if kurts {
                        match reg.given.get(uid) {
                            None => say(
                                Level::Error,
                                at,
                                format!(
                                    "concept `{name}`: its ID `{uid}` is not in kb/ids.toml; add `\"{uid}\" = \"{name}\"` \
                                     under [given]"
                                ),
                            ),
                            Some(symbol) if symbol != name && !c.was.contains(symbol) => say(
                                Level::Error,
                                at,
                                format!(
                                    "kb/ids.toml gives `{uid}` to `{symbol}`, not to `{name}`: an ID is never moved to \
                                     another concept"
                                ),
                            ),
                            Some(_) => {}
                        }
                        if reg.retired(uid).is_some() {
                            say(
                                Level::Error,
                                at,
                                format!(
                                    "concept `{name}`: `{uid}` was retired, and a retired ID is never given again; give \
                                     it `{}`",
                                    fresh(false)
                                ),
                            );
                        }
                    }
                }
            },
        }
        for w in &c.was {
            if !kurt_kernel::is_symbol_name(w) {
                say(Level::Error, at, format!("concept `{name}`: `{w}`, which it went by, is not a symbol"));
            } else if kb.concept(w).is_some() {
                say(Level::Error, at, format!("concept `{name}` went by `{w}`, which is the symbol of a concept now"));
            } else if let Some(other) = kb.concept_formerly(w)
                && other.id != *name
            {
                say(Level::Error, at, format!("both `{}` and `{name}` went by `{w}`", other.id));
            }
        }
        for (&system, id) in &c.same_as {
            if !system.is_valid(id) {
                say(
                    Level::Error,
                    at,
                    format!("concept `{name}`: `{id}` is not written as {} writes its entries", system.name()),
                );
            } else if let Some(other) = same.insert((system, system.key(id)), name) {
                say(
                    Level::Error,
                    at,
                    format!(
                        "concept `{name}`: {id} of {} is the same as `{other}` already, and an entry is the same as \
                         one concept at most (use close_to)",
                        system.name()
                    ),
                );
            }
        }
        for near in &c.close_to {
            if near.ids.is_empty() {
                say(Level::Error, at, format!("concept `{name}`: an entry of close_to names nothing"));
            }
            if near.note.trim().is_empty() {
                say(Level::Error, at, format!("concept `{name}`: say in `note` how what it is close to differs"));
            }
            for (&system, id) in &near.ids {
                if !system.is_valid(id) {
                    say(
                        Level::Error,
                        at,
                        format!("concept `{name}`: `{id}` is not written as {} writes its entries", system.name()),
                    );
                }
                if c.same_as.get(&system).is_some_and(|s| system.key(s) == system.key(id)) {
                    say(
                        Level::Error,
                        at,
                        format!("concept `{name}`: {id} of {} cannot be both the same and near", system.name()),
                    );
                }
            }
        }
    }

    let at = "kb/ids.toml";
    for (uid, symbol) in &reg.given {
        if !ids::is_id(uid) {
            say(Level::Error, at, format!("`{uid}` is not a concept ID"));
            continue;
        }
        if ids::is_own(uid) {
            say(Level::Error, at, format!("`{uid}` begins with 0, which is for concepts of one's own"));
        }
        match (kb.concept_by_uid(uid), reg.retired(uid)) {
            (None, None) => say(
                Level::Error,
                at,
                format!(
                    "`{uid}` was given to `{symbol}`, which no concept has now: retire it under [[retired]] rather than \
                     let it go"
                ),
            ),
            (Some(c), Some(_)) => say(Level::Error, at, format!("`{uid}` is retired, yet `{}` has it", c.id)),
            _ => {}
        }
    }
    let mut retired = BTreeSet::new();
    for r in &reg.retired {
        let id = &r.id;
        if !retired.insert(id) {
            say(Level::Error, at, format!("`{id}` is retired twice"));
        }
        if !reg.given.contains_key(id) {
            say(Level::Error, at, format!("`{id}` is retired but was never given: add it under [given]"));
        }
        if !register::is_date(&r.date) {
            say(Level::Error, at, format!("the retirement of `{id}`: write its date as YYYY-MM-DD"));
        }
        for s in &r.successors {
            if !reg.given.contains_key(s) {
                say(Level::Error, at, format!("the retirement of `{id}` names `{s}`, which was never given"));
            }
        }
    }
}

fn src(s: &Option<String>) -> String {
    s.clone().unwrap_or_else(|| "<generated>".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kb(concepts: &str, register: &str) -> KnowledgeBase {
        KnowledgeBase::from_sources(vec![
            crate::SourceFile { path: "kb/concepts/test.toml".into(), text: concepts.into() },
            crate::SourceFile { path: "kb/ids.toml".into(), text: register.into() },
        ])
        .expect("loads")
    }

    fn with_id(payload: &str) -> String {
        format!("{payload}{}", ids::check_char(payload).unwrap())
    }

    fn messages(kb: &KnowledgeBase) -> Vec<String> {
        lint(kb).into_iter().map(|i| i.message).collect()
    }

    #[test]
    fn the_promises_of_concept_ids_are_kept() {
        let (a, b) = (with_id("4FQ2K"), with_id("7HD3M"));
        let concept = |id: &str, uid: &str| {
            format!(
                "[[concept]]\nid = \"{id}\"\nuid = \"{uid}\"\nname = \"{id}\"\nkind = \"primitive\"\nsummary = \".\"\n"
            )
        };
        let fine = kb(&concept("owf", &a), &format!("[given]\n\"{a}\" = \"owf\"\n"));
        assert!(messages(&fine).is_empty(), "{:?}", messages(&fine));

        // No ID: one is proposed.
        let none = kb("[[concept]]\nid = \"owf\"\nname = \"x\"\nkind = \"primitive\"\nsummary = \".\"\n", "");
        let said = messages(&none);
        assert!(said.iter().any(|m| m.contains("has no ID: give it `uid = ")), "{said:?}");

        // A mistyped ID, one in lower case, one not registered.
        let slip = format!("{}{}", &a[..5], if a.ends_with('A') { 'B' } else { 'A' });
        assert!(messages(&kb(&concept("owf", &slip), "")).iter().any(|m| m.contains("check character")));
        let said = messages(&kb(&concept("owf", &a.to_lowercase()), &format!("[given]\n\"{a}\" = \"owf\"\n")));
        assert!(said.iter().any(|m| m.contains("as IDs are written")), "{said:?}");
        assert!(messages(&kb(&concept("owf", &a), "")).iter().any(|m| m.contains("is not in kb/ids.toml")));

        // Moved to another concept, or let go without being retired.
        let moved = kb(&concept("prg", &a), &format!("[given]\n\"{a}\" = \"owf\"\n"));
        assert!(messages(&moved).iter().any(|m| m.contains("never moved")));
        let gone = kb(&concept("owf", &a), &format!("[given]\n\"{a}\" = \"owf\"\n\"{b}\" = \"prg\"\n"));
        assert!(messages(&gone).iter().any(|m| m.contains("retire it")));

        // An entry of another system the same as two concepts.
        let twice = format!(
            "{}same_as = {{ wikidata = \"Q720931\" }}\n{}same_as = {{ wikidata = \"Q720931\" }}\nclose_to = [{{ math2 = \"RA37YDW2TY\", note = \"\" }}]\n",
            concept("owf", &a),
            concept("prg", &b)
        );
        let said = messages(&kb(&twice, &format!("[given]\n\"{a}\" = \"owf\"\n\"{b}\" = \"prg\"\n")));
        assert!(said.iter().any(|m| m.contains("one concept at most")), "{said:?}");
        assert!(said.iter().any(|m| m.contains("say in `note`")), "{said:?}");
    }

    #[test]
    fn embedded_knowledge_base_is_clean() {
        let kb = KnowledgeBase::load().expect("knowledge base loads");
        let issues = lint(&kb);
        let rendered: Vec<String> =
            issues.iter().map(|i| format!("{:?} {}: {}", i.level, i.location, i.message)).collect();
        assert!(issues.is_empty(), "lint issues:\n{}", rendered.join("\n"));
    }
}
