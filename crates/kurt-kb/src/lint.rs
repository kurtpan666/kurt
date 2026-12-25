//! Integrity checks for the knowledge base.
//!
//! The most important one is consistency: the saturated base model must not
//! derive any `inconsistent*` atom. Others catch dangling citations, typos in
//! concept ids, missing advice templates and ambiguous aliases.

use std::collections::BTreeSet;

use kurt_kernel::Term;
use serde::Serialize;

use crate::KnowledgeBase;
use crate::reason::{parse_hypotheses, prove};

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
    out
}

fn src(s: &Option<String>) -> String {
    s.clone().unwrap_or_else(|| "<generated>".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_knowledge_base_is_clean() {
        let kb = KnowledgeBase::load().expect("knowledge base loads");
        let issues = lint(&kb);
        let rendered: Vec<String> =
            issues.iter().map(|i| format!("{:?} {}: {}", i.level, i.location, i.message)).collect();
        assert!(issues.is_empty(), "lint issues:\n{}", rendered.join("\n"));
    }
}
