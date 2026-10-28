//! Exporting Kurt certificates to other proof assistants.
//!
//! The exported development declares an inductive type of the terms that
//! occur, one opaque predicate per Kurt predicate, the facts and rules the
//! derivation uses as axioms (with their citations as comments), and proves
//! the goal by replaying the derivation line by line. Re-checking it in Coq,
//! Lean or Isabelle gives an independent second kernel: a bug in Kurt's own
//! checker would have to coincide with a bug in theirs to go unnoticed.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::sync::Arc;

use kurt_kernel::{Certificate, Justification, Rule, Term, Theory, builtin, check};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    Coq,
    Lean,
    Isabelle,
}

impl Target {
    pub fn tool(self) -> &'static str {
        match self {
            Target::Coq => "coq",
            Target::Lean => "lean",
            Target::Isabelle => "isabelle",
        }
    }

    pub fn file_name(self) -> &'static str {
        match self {
            Target::Coq => "KurtCertificate.v",
            Target::Lean => "KurtCertificate.lean",
            Target::Isabelle => "Kurt_Certificate.thy",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ExportError {
    #[error("the certificate does not check: {0}")]
    Invalid(String),
    #[error("built-in `{0}` cannot be exported yet")]
    Builtin(String),
}

/// Names for everything in the exported signature.
struct Sig {
    constants: BTreeMap<Term, String>,
    functions: BTreeMap<(Arc<str>, usize), String>,
    predicates: BTreeMap<(String, usize), String>,
}

fn sanitize(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect()
}

impl Sig {
    fn collect(cert: &Certificate, rules: &[&Rule]) -> Sig {
        let mut sig = Sig { constants: BTreeMap::new(), functions: BTreeMap::new(), predicates: BTreeMap::new() };
        let mut atoms: Vec<&Term> = cert.lines.iter().map(|l| &l.atom).collect();
        atoms.extend(cert.hypotheses.iter());
        for r in rules {
            atoms.push(&r.head);
            atoms.extend(r.body.iter());
        }
        for a in atoms {
            if let Some((p, n)) = a.functor()
                && builtin::arity(p).is_none()
            {
                sig.predicates.entry((p.to_string(), n)).or_insert_with(|| format!("p_{}", sanitize(p)));
            }
            for arg in a.args() {
                sig.term(arg);
            }
        }
        let mut counter = 0;
        for (t, name) in sig.constants.iter_mut() {
            *name = match t {
                Term::Sym(s) => format!("c_{}", sanitize(s)),
                Term::Int(i) => format!("c_int_{}", if *i < 0 { format!("m{}", -i) } else { i.to_string() }),
                _ => {
                    counter += 1;
                    format!("c_str_{counter}")
                }
            };
        }
        sig
    }

    fn term(&mut self, t: &Term) {
        match t {
            Term::Sym(_) | Term::Str(_) | Term::Int(_) => {
                self.constants.entry(t.clone()).or_default();
            }
            Term::App(f, args) => {
                self.functions
                    .entry((f.clone(), args.len()))
                    .or_insert_with(|| format!("f_{}_{}", sanitize(f), args.len()));
                for a in args.iter() {
                    self.term(a);
                }
            }
            Term::Var(_) => {}
        }
    }
}

fn var_name(v: &str) -> String {
    let s = sanitize(v);
    if s.starts_with('_') { format!("v{s}") } else { s }
}

/// Renders a term; `qual` qualifies constructors (`Term.` in Lean).
fn render(sig: &Sig, t: &Term, qual: &str) -> String {
    match t {
        Term::Var(v) => var_name(v),
        Term::App(f, args) => {
            let name = &sig.functions[&(f.clone(), args.len())];
            let parts: Vec<String> = args.iter().map(|a| render(sig, a, qual)).collect();
            format!("({qual}{name} {})", parts.join(" "))
        }
        other => format!("{qual}{}", sig.constants[other]),
    }
}

fn render_atom(sig: &Sig, a: &Term, qual: &str, target: Target) -> String {
    if let Some((p, 2)) = a.functor()
        && builtin::arity(p).is_some()
    {
        let (x, y) = (render(sig, &a.args()[0], qual), render(sig, &a.args()[1], qual));
        return match target {
            Target::Coq => format!("{x} <> {y}"),
            Target::Lean => format!("{x} ≠ {y}"),
            Target::Isabelle => format!("{x} ~= {y}"),
        };
    }
    let (p, n) = a.functor().unwrap_or(("false", 0));
    let name = &sig.predicates[&(p.to_string(), n)];
    if a.args().is_empty() {
        name.clone()
    } else {
        let parts: Vec<String> = a.args().iter().map(|x| render(sig, x, qual)).collect();
        format!("{name} {}", parts.join(" "))
    }
}

fn comment(target: Target, text: &str) -> String {
    let text = text.replace("*)", "* )").replace("-/", "- /");
    match target {
        Target::Coq | Target::Isabelle => format!("(* {text} *)"),
        Target::Lean => format!("-- {text}"),
    }
}

/// Exports `cert` (checked against `theory` first) to `target`.
pub fn export(theory: &Theory, cert: &Certificate, target: Target) -> Result<String, ExportError> {
    check(theory, cert).map_err(|e| ExportError::Invalid(e.to_string()))?;

    // Facts, rules and hypotheses used, in order of first use.
    let mut fact_ids: Vec<String> = Vec::new();
    let mut rule_ids: Vec<String> = Vec::new();
    let mut hyps: Vec<Term> = Vec::new();
    for l in &cert.lines {
        match &l.by {
            Justification::Axiom { fact } if !fact_ids.contains(fact) => fact_ids.push(fact.clone()),
            Justification::Rule { rule, .. } if !rule_ids.contains(rule) => rule_ids.push(rule.clone()),
            Justification::Hypothesis if !hyps.contains(&l.atom) => hyps.push(l.atom.clone()),
            Justification::Builtin => {
                let (p, _) = l.atom.functor().unwrap_or(("?", 0));
                if p != "neq" {
                    return Err(ExportError::Builtin(p.to_string()));
                }
            }
            _ => {}
        }
    }
    let rules: Vec<&Rule> = rule_ids.iter().filter_map(|r| theory.rule(r)).collect();
    for r in &rules {
        for b in &r.body {
            if let Some((p, _)) = b.functor()
                && builtin::arity(p).is_some()
                && p != "neq"
            {
                return Err(ExportError::Builtin(p.to_string()));
            }
        }
    }
    let sig = Sig::collect(cert, &rules);
    let fact_name = |id: &str| format!("ax_{}", fact_ids.iter().position(|f| f == id).unwrap_or(0));
    let rule_name = |id: &str| format!("r_{}", sanitize(id));
    let hyp_name = |a: &Term| format!("h_{}", hyps.iter().position(|h| h == a).unwrap_or(0));
    let qual = if target == Target::Lean { "Term." } else { "" };

    let mut o = String::new();
    let _ = writeln!(
        o,
        "{}",
        comment(
            target,
            &format!("Generated by Kurt. Certificate {} for {} in theory {}.", cert.digest(), cert.goal, cert.theory)
        )
    );
    let _ = writeln!(
        o,
        "{}\n",
        comment(
            target,
            "Facts and rules of Kurt's knowledge base appear as axioms; the theorem replays the derivation."
        )
    );

    // ----------------------------------------------------------- signature
    let mut ctors: Vec<String> = vec!["c_unit0".to_string()];
    let ty = match target {
        Target::Coq => "term",
        Target::Lean => "Term",
        Target::Isabelle => "kterm",
    };
    for name in sig.constants.values() {
        ctors.push(name.clone());
    }
    let arrow = |n: usize, target: Target| -> String {
        let a = match target {
            Target::Coq => " -> ",
            Target::Lean => " → ",
            Target::Isabelle => " => ",
        };
        vec![ty; n + 1].join(a)
    };
    match target {
        Target::Coq => {
            let _ = writeln!(o, "Inductive term : Type :=");
            for c in &ctors {
                let _ = writeln!(o, "  | {c} : term");
            }
            for ((_, n), name) in &sig.functions {
                let _ = writeln!(o, "  | {name} : {}", arrow(*n, target));
            }
            let _ = writeln!(o, ".\n");
            for ((_, n), name) in &sig.predicates {
                let ty =
                    if *n == 0 { "Prop".to_string() } else { format!("{} -> Prop", vec!["term"; *n].join(" -> ")) };
                let _ = writeln!(o, "Parameter {name} : {ty}.");
            }
        }
        Target::Lean => {
            let _ = writeln!(o, "inductive Term where");
            for c in &ctors {
                let _ = writeln!(o, "  | {c} : Term");
            }
            for ((_, n), name) in &sig.functions {
                let _ = writeln!(o, "  | {name} : {}", arrow(*n, target));
            }
            let _ = writeln!(o, "  deriving DecidableEq\n");
            for ((_, n), name) in &sig.predicates {
                let ty =
                    if *n == 0 { "Prop".to_string() } else { format!("{} → Prop", vec!["Term"; *n].join(" → ")) };
                let _ = writeln!(o, "axiom {name} : {ty}");
            }
        }
        Target::Isabelle => {
            let _ = writeln!(o, "theory Kurt_Certificate\n  imports Main\nbegin\n");
            let mut parts: Vec<String> = ctors.clone();
            for ((_, n), name) in &sig.functions {
                parts.push(format!("{name} {}", vec!["kterm"; *n].join(" ")));
            }
            let _ = writeln!(o, "datatype kterm = {}\n", parts.join(" | "));
            for ((_, n), name) in &sig.predicates {
                let ty =
                    if *n == 0 { "bool".to_string() } else { format!("{} => bool", vec!["kterm"; *n].join(" => ")) };
                let _ = writeln!(o, "consts {name} :: \"{ty}\"");
            }
        }
    }
    let _ = writeln!(o);

    // ------------------------------------------------------------- axioms
    let meta_note = |cite: &[String], note: &Option<String>| {
        let mut s = String::new();
        if !cite.is_empty() {
            s.push_str(&format!("[{}]", cite.join(", ")));
        }
        if let Some(n) = note {
            if !s.is_empty() {
                s.push(' ');
            }
            s.push_str(n);
        }
        s
    };
    let mut isa_axioms: Vec<String> = Vec::new();
    for id in &fact_ids {
        let Some(f) = theory.fact(id) else { continue };
        let stmt = render_atom(&sig, &f.atom, qual, target);
        let note = meta_note(&f.meta.cite, &f.meta.note);
        let header = comment(target, &format!("{}{}{}", f.atom.pretty(), if note.is_empty() { "" } else { " " }, note));
        match target {
            Target::Coq => {
                let _ = writeln!(o, "{header}\nAxiom {} : {stmt}.", fact_name(id));
            }
            Target::Lean => {
                let _ = writeln!(o, "{header}\naxiom {} : {stmt}", fact_name(id));
            }
            Target::Isabelle => isa_axioms.push(format!("  {header}\n  {}: \"{stmt}\"", fact_name(id))),
        }
    }
    for r in &rules {
        let vars: Vec<String> = r.vars().iter().map(|v| var_name(v)).collect();
        // Non-built-in premises first; built-ins (disequalities) last.
        let mut premises: Vec<&Term> = r.body.iter().filter(|b| !is_builtin(b)).collect();
        premises.extend(r.body.iter().filter(|b| is_builtin(b)));
        let prem: Vec<String> = premises.iter().map(|b| render_atom(&sig, b, qual, target)).collect();
        let head = render_atom(&sig, &r.head, qual, target);
        let note = meta_note(&r.meta.cite, &r.meta.note);
        let header = comment(target, &format!("rule {}{}{}", r.id, if note.is_empty() { "" } else { ": " }, note));
        match target {
            Target::Coq => {
                let binder =
                    if vars.is_empty() { String::new() } else { format!("forall {} : term, ", vars.join(" ")) };
                let _ = writeln!(o, "{header}\nAxiom {} : {binder}{} -> {head}.", rule_name(&r.id), prem.join(" -> "));
            }
            Target::Lean => {
                let binder = if vars.is_empty() { String::new() } else { format!("∀ ({} : Term), ", vars.join(" ")) };
                let _ = writeln!(o, "{header}\naxiom {} : {binder}{} → {head}", rule_name(&r.id), prem.join(" → "));
            }
            Target::Isabelle => {
                let binder = if vars.is_empty() { String::new() } else { format!("!!{}. ", vars.join(" ")) };
                isa_axioms.push(format!(
                    "  {header}\n  {}: \"{binder}{} ==> {head}\"",
                    rule_name(&r.id),
                    prem.join(" ==> ")
                ))
            }
        }
    }
    if target == Target::Isabelle && !isa_axioms.is_empty() {
        let _ = writeln!(o, "axiomatization where\n{}\n", isa_axioms.join(" and\n"));
    }
    let _ = writeln!(o);

    // -------------------------------------------------------------- proof
    let goal = render_atom(&sig, &cert.goal, qual, target);
    let mut builtin_lines: BTreeSet<usize> = BTreeSet::new();
    let mut steps: Vec<String> = Vec::new();
    for (n, l) in cert.lines.iter().enumerate() {
        let atom = render_atom(&sig, &l.atom, qual, target);
        let step = match &l.by {
            Justification::Builtin => {
                builtin_lines.insert(n);
                continue;
            }
            Justification::Axiom { fact } => match target {
                Target::Coq => format!("  pose proof {} as l{n}.", fact_name(fact)),
                Target::Lean => format!("  have l{n} : {atom} := {}", fact_name(fact)),
                Target::Isabelle => format!("  have l{n}: \"{atom}\" by (rule {})", fact_name(fact)),
            },
            Justification::Hypothesis => match target {
                Target::Coq => format!("  pose proof {} as l{n}.", hyp_name(&l.atom)),
                Target::Lean => format!("  have l{n} : {atom} := {}", hyp_name(&l.atom)),
                Target::Isabelle => format!("  have l{n}: \"{atom}\" by (rule {})", hyp_name(&l.atom)),
            },
            Justification::Rule { rule, subst, from } => {
                let r = theory.rule(rule).ok_or_else(|| ExportError::Invalid(format!("unknown rule {rule}")))?;
                let args: Vec<String> = r
                    .vars()
                    .iter()
                    .map(|v| subst.get(v.as_ref()).map(|t| render(&sig, t, qual)).unwrap_or_default())
                    .collect();
                // Premises in the order of the exported axiom.
                let mut order: Vec<usize> = (0..r.body.len()).filter(|&i| !is_builtin(&r.body[i])).collect();
                order.extend((0..r.body.len()).filter(|&i| is_builtin(&r.body[i])));
                match target {
                    Target::Coq | Target::Lean => {
                        let prem: Vec<String> = order
                            .iter()
                            .map(|&i| {
                                if builtin_lines.contains(&from[i]) || is_builtin(&r.body[i]) {
                                    if target == Target::Coq {
                                        "ltac:(congruence)".to_string()
                                    } else {
                                        "(by decide)".to_string()
                                    }
                                } else {
                                    format!("l{}", from[i])
                                }
                            })
                            .collect();
                        if target == Target::Coq {
                            format!("  pose proof ({} {} {}) as l{n}.", rule_name(rule), args.join(" "), prem.join(" "))
                        } else {
                            format!("  have l{n} : {atom} := {} {} {}", rule_name(rule), args.join(" "), prem.join(" "))
                        }
                    }
                    Target::Isabelle => {
                        let ofs: Vec<String> = order
                            .iter()
                            .filter(|&&i| !is_builtin(&r.body[i]))
                            .map(|&i| format!("l{}", from[i]))
                            .collect();
                        let has_builtin = r.body.iter().any(is_builtin);
                        format!(
                            "  have l{n}: \"{atom}\" by (rule {}[OF {}]){}",
                            rule_name(rule),
                            ofs.join(" "),
                            if has_builtin { " simp" } else { "" }
                        )
                    }
                }
            }
        };
        steps.push(step);
    }
    let last = cert.lines.len() - 1;
    match target {
        Target::Coq => {
            let _ = writeln!(o, "Section Kurt.");
            for h in &hyps {
                let _ = writeln!(o, "Hypothesis {} : {}.", hyp_name(h), render_atom(&sig, h, qual, target));
            }
            let _ = writeln!(o, "\nTheorem kurt_goal : {goal}.\nProof.");
            for s in &steps {
                let _ = writeln!(o, "{s}");
            }
            let _ = writeln!(o, "  exact l{last}.\nQed.\n\nEnd Kurt.");
        }
        Target::Lean => {
            let params: Vec<String> =
                hyps.iter().map(|h| format!("({} : {})", hyp_name(h), render_atom(&sig, h, qual, target))).collect();
            let _ = writeln!(
                o,
                "theorem kurt_goal{}{} : {goal} := by",
                if params.is_empty() { "" } else { " " },
                params.join(" ")
            );
            for s in &steps {
                let _ = writeln!(o, "{s}");
            }
            let _ = writeln!(o, "  exact l{last}");
        }
        Target::Isabelle => {
            let _ = writeln!(o, "theorem kurt_goal:");
            for h in &hyps {
                let _ = writeln!(o, "  assumes {}: \"{}\"", hyp_name(h), render_atom(&sig, h, qual, target));
            }
            let _ = writeln!(o, "  shows \"{goal}\"\nproof -");
            for s in &steps {
                let _ = writeln!(o, "{s}");
            }
            let _ = writeln!(o, "  show ?thesis by (rule l{last})\nqed\n\nend");
        }
    }
    Ok(o)
}

fn is_builtin(t: &Term) -> bool {
    t.functor().is_some_and(|(p, _)| builtin::arity(p).is_some())
}

/// The ROOT file `isabelle build -D` needs next to the exported theory.
pub const ISABELLE_ROOT: &str = "session Kurt_Certificate = HOL +\n  theories Kurt_Certificate\n";
