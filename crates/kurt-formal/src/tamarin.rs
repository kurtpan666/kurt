//! Compiled protocols → Tamarin (multiset rewriting with pattern matching on
//! received messages and an equality restriction for signature checks).
//!
//! Long-term values are registered per agent (or per group of agents for
//! shared keys) and can be revealed to the adversary, which turns their
//! owner dishonest. Each role runs with arbitrary agent names `$A`, `$B`, ...
//! and every claim records `Honest` for the agents of its session; the
//! lemmas hold unless one of those agents was revealed, as in the Tamarin
//! manual's formulation of secrecy and injective agreement.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::protocol::{Compiled, L, RoleScript, Step, T};
use crate::proverif::is_public_value;

struct Names<'a> {
    fresh: BTreeSet<&'a str>,
    /// Parameters that are spelled out instead of stored in the state.
    subst: BTreeMap<String, String>,
}

fn id(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect()
}

fn agent_var(role: &str) -> String {
    format!("${}", id(role))
}

impl Names<'_> {
    fn var(&self, v: &str) -> String {
        if let Some(e) = self.subst.get(v) {
            e.clone()
        } else if self.fresh.contains(v) {
            format!("~{}", id(v))
        } else {
            id(v)
        }
    }

    fn expr(&self, l: &L) -> String {
        match l {
            L::Var(v) => self.var(v),
            L::Const(c) => format!("'{}'", id(c)),
            L::Agent(r) => agent_var(r),
            L::Tuple(ls) => format!("<{}>", ls.iter().map(|x| self.expr(x)).collect::<Vec<_>>().join(", ")),
            L::App(f, args) => {
                format!("{}({})", id(f), args.iter().map(|x| self.expr(x)).collect::<Vec<_>>().join(", "))
            }
            L::Exp(b, e) => format!("{}^{}", self.atomic(b), self.atomic(e)),
        }
    }

    fn atomic(&self, l: &L) -> String {
        match l {
            L::Exp(..) => format!("({})", self.expr(l)),
            _ => self.expr(l),
        }
    }
}

/// An ideal term with long-term names as fresh variables.
fn ideal(t: &T, agent: &dyn Fn(&str) -> String) -> String {
    match t {
        T::Name(n) => format!("~{}", id(n)),
        T::Const(c) => format!("'{}'", id(c)),
        T::Agent(r) => agent(r),
        T::Tuple(ts) => format!("<{}>", ts.iter().map(|x| ideal(x, agent)).collect::<Vec<_>>().join(", ")),
        T::App(f, args) => {
            format!("{}({})", id(f), args.iter().map(|x| ideal(x, agent)).collect::<Vec<_>>().join(", "))
        }
        T::Exp(b, es) => es.iter().fold(ideal(b, agent), |acc, e| format!("{acc}^{}", ideal(e, agent))),
    }
}

/// Variables of an expression in order of first occurrence.
fn vars_of(l: &L, out: &mut Vec<String>) {
    match l {
        L::Var(v) => {
            if !out.contains(v) {
                out.push(v.clone());
            }
        }
        L::Const(_) | L::Agent(_) => {}
        L::Tuple(ls) | L::App(_, ls) => ls.iter().for_each(|x| vars_of(x, out)),
        L::Exp(b, e) => {
            vars_of(b, out);
            vars_of(e, out);
        }
    }
}

fn names_of(t: &T, out: &mut BTreeSet<String>) {
    match t {
        T::Name(n) => {
            out.insert(n.clone());
        }
        T::Const(_) | T::Agent(_) => {}
        T::Tuple(ts) | T::App(_, ts) => ts.iter().for_each(|x| names_of(x, out)),
        T::Exp(b, es) => {
            names_of(b, out);
            es.iter().for_each(|x| names_of(x, out));
        }
    }
}

/// A group of long-term names known by the same roles.
struct Group {
    roles: Vec<String>,
    names: Vec<String>,
    /// Initial knowledge derived from the group's names by roles outside it:
    /// (parameter name, term).
    derived: Vec<(String, T)>,
}

impl Group {
    fn tag(&self) -> String {
        if self.roles.is_empty() {
            "global".into()
        } else {
            self.roles.iter().map(|r| id(r)).collect::<Vec<_>>().join("_")
        }
    }

    fn agent_vars(&self) -> Vec<String> {
        match self.roles.len() {
            1 => vec!["$X".into()],
            n => (1..=n).map(|i| format!("$X{i}")).collect(),
        }
    }
}

fn groups(c: &Compiled) -> Vec<Group> {
    let mut by_roles: BTreeMap<Vec<String>, Vec<String>> = BTreeMap::new();
    for (n, rs) in &c.knowers {
        by_roles.entry(rs.clone()).or_default().push(n.clone());
    }
    let mut out: Vec<Group> =
        by_roles.into_iter().map(|(roles, names)| Group { roles, names, derived: Vec::new() }).collect();
    for r in &c.roles {
        for (local, t) in &r.params {
            if matches!(t, T::Name(_)) {
                continue;
            }
            let mut ns = BTreeSet::new();
            names_of(t, &mut ns);
            if ns.iter().all(|n| c.knowers.get(n).is_some_and(|k| k.contains(&r.role))) {
                continue;
            }
            if let Some(g) = out.iter_mut().find(|g| ns.iter().all(|n| g.names.contains(n)))
                && !g.derived.iter().any(|(l, _)| l == local)
            {
                g.derived.push((local.clone(), t.clone()));
            }
        }
    }
    out
}

pub fn render(c: &Compiled) -> String {
    let p = &c.protocol;
    let mut o = String::new();
    let _ = writeln!(
        o,
        "/* Generated by Kurt from protocol {}{}. */\ntheory {}\nbegin\n",
        p.name,
        p.title.as_ref().map(|t| format!(": {t}")).unwrap_or_default(),
        id(&p.name)
    );
    let mut builtins = vec!["hashing"];
    if c.functions.contains("exp") {
        builtins.push("diffie-hellman");
    }
    if c.functions.contains("sign") {
        builtins.push("signing");
    }
    if c.functions.contains("senc") {
        builtins.push("symmetric-encryption");
    }
    if c.functions.contains("aenc") {
        builtins.push("asymmetric-encryption");
    }
    let _ = writeln!(o, "builtins: {}\n", builtins.join(", "));
    let mut fns: Vec<String> = Vec::new();
    if c.functions.contains("mac") {
        fns.push("mac/2".into());
    }
    if c.functions.contains("pk") && !c.functions.contains("sign") && !c.functions.contains("aenc") {
        fns.push("pk/1".into());
    }
    let mut user: BTreeSet<(String, usize)> = BTreeSet::new();
    fn walk(t: &T, out: &mut BTreeSet<(String, usize)>) {
        match t {
            T::App(f, args) => {
                if !crate::protocol::BUILTINS.contains(&f.as_str()) {
                    out.insert((f.clone(), args.len()));
                }
                args.iter().for_each(|a| walk(a, out));
            }
            T::Tuple(ts) => ts.iter().for_each(|a| walk(a, out)),
            T::Exp(b, es) => {
                walk(b, out);
                es.iter().for_each(|a| walk(a, out));
            }
            _ => {}
        }
    }
    for m in &p.messages {
        walk(&m.term, &mut user);
    }
    for items in p.knows.values() {
        items.iter().for_each(|t| walk(t, &mut user));
    }
    fns.extend(user.iter().map(|(f, n)| format!("{}/{n}", id(f))));
    if !fns.is_empty() {
        let _ = writeln!(o, "functions: {}\n", fns.join(", "));
    }
    let _ = writeln!(o, "restriction Equality:\n  \"All x y #i. Eq(x, y) @ #i ==> x = y\"\n");

    // Long-term values: registration, uniqueness and reveal.
    let groups = groups(c);
    for g in &groups {
        let tag = g.tag();
        let xs = g.agent_vars();
        let x_of = |r: &str| -> String {
            g.roles.iter().position(|x| x == r).and_then(|i| xs.get(i).cloned()).unwrap_or_else(|| agent_var(r))
        };
        let prem: Vec<String> = g.names.iter().map(|n| format!("Fr(~{})", id(n))).collect();
        let mut ltk_args = xs.clone();
        ltk_args.extend(g.names.iter().map(|n| format!("~{}", id(n))));
        let mut concl = vec![format!("!Ltk_{tag}({})", ltk_args.join(", "))];
        for (local, t) in &g.derived {
            let value = ideal(t, &x_of);
            let mut args = xs.clone();
            args.push(value.clone());
            concl.push(format!("!Pub_{}({})", id(local), args.join(", ")));
            if is_public_value(t) {
                concl.push(format!("Out({value})"));
            }
        }
        let _ = writeln!(
            o,
            "rule Register_{tag}:\n  [ {} ]\n--[ Register_{tag}({}) ]->\n  [ {} ]\n",
            prem.join(", "),
            xs.join(", "),
            concl.join(", ")
        );
        let plain: Vec<String> = xs.iter().map(|x| x.trim_start_matches('$').to_string()).collect();
        let bound = if plain.is_empty() { String::new() } else { format!("{} ", plain.join(" ")) };
        let _ = writeln!(
            o,
            "restriction unique_{tag}:\n  \"All {bound}#i #j. Register_{tag}({args}) @ #i & Register_{tag}({args}) @ #j ==> #i = #j\"\n",
            args = plain.join(", ")
        );
        if !g.roles.is_empty() {
            let ks: Vec<String> = (1..=g.names.len()).map(|i| format!("k{i}")).collect();
            let mut args = plain.clone();
            args.extend(ks.iter().cloned());
            let leaked = if ks.len() == 1 { ks[0].clone() } else { format!("<{}>", ks.join(", ")) };
            for (j, x) in plain.iter().enumerate() {
                let suffix = if plain.len() == 1 { String::new() } else { format!("_{}", j + 1) };
                let _ = writeln!(
                    o,
                    "rule Reveal_{tag}{suffix}:\n  [ !Ltk_{tag}({}) ]\n--[ Reveal({x}) ]->\n  [ Out({leaked}) ]\n",
                    args.join(", ")
                );
            }
        }
    }

    // Roles.
    let roles: Vec<&RoleScript> = c.roles.iter().collect();
    let agents: Vec<String> = p.roles.iter().map(|r| agent_var(r)).collect();
    let honest: Vec<String> = agents.iter().map(|a| format!("Honest({a})")).collect();
    let mut lemmas: Vec<String> = Vec::new();
    let mut finishes: Vec<String> = Vec::new();
    for r in &roles {
        let mut fresh: BTreeSet<&str> = c.long_term.iter().map(String::as_str).collect();
        for n in c.fresh.get(&r.role).into_iter().flatten() {
            fresh.insert(n);
        }
        let mut names = Names { fresh, subst: BTreeMap::new() };
        let rn = id(&r.role);
        // Initial premises: the role's own long-term values and the public
        // values of its peers, looked up by agent name.
        let mut init: Vec<String> = Vec::new();
        let mut state: Vec<String> = Vec::new();
        for g in &groups {
            if g.roles.contains(&r.role) {
                let mut args: Vec<String> = g.roles.iter().map(|x| agent_var(x)).collect();
                args.extend(g.names.iter().map(|n| format!("~{}", id(n))));
                init.push(format!("!Ltk_{}({})", g.tag(), args.join(", ")));
            }
        }
        for (local, t) in &r.params {
            if let T::Name(_) = t {
                state.push(local.clone());
                continue;
            }
            match groups.iter().find(|g| g.derived.iter().any(|(l, _)| l == local)) {
                Some(g) => {
                    let mut args: Vec<String> = g.roles.iter().map(|x| agent_var(x)).collect();
                    args.push(id(local));
                    init.push(format!("!Pub_{}({})", id(local), args.join(", ")));
                    state.push(local.clone());
                }
                None => {
                    // Computed from long-term values; look up the groups the
                    // role does not belong to (the role only ever uses the
                    // derived value, so this models a trusted directory).
                    let mut ns = BTreeSet::new();
                    names_of(t, &mut ns);
                    for g in &groups {
                        if !g.roles.contains(&r.role) && g.names.iter().any(|n| ns.contains(n)) {
                            let mut args: Vec<String> = g.roles.iter().map(|x| agent_var(x)).collect();
                            args.extend(g.names.iter().map(|n| format!("~{}", id(n))));
                            let fact = format!("!Ltk_{}({})", g.tag(), args.join(", "));
                            if !init.contains(&fact) {
                                init.push(fact);
                            }
                        }
                    }
                    names.subst.insert(local.clone(), ideal(t, &agent_var));
                }
            }
        }
        // Split into segments at receives.
        let mut segments: Vec<Vec<&Step>> = vec![Vec::new()];
        for s in &r.steps {
            if matches!(s, Step::Recv { .. }) {
                segments.push(Vec::new());
            }
            if let Some(last) = segments.last_mut() {
                last.push(s);
            }
        }
        let nseg = segments.len();
        for (k, seg) in segments.iter().enumerate() {
            if seg.is_empty() && k > 0 {
                continue;
            }
            let mut pre: Vec<String> = Vec::new();
            let mut actions: Vec<String> = Vec::new();
            let mut post: Vec<String> = Vec::new();
            let st = |vars: &[String]| -> String {
                let mut a = agents.clone();
                a.extend(vars.iter().map(|v| names.var(v)));
                a.join(", ")
            };
            if k == 0 {
                pre.extend(init.iter().cloned());
            } else {
                pre.push(format!("St_{rn}_{k}({})", st(&state)));
            }
            let mut claims = false;
            for s in seg {
                match s {
                    Step::Recv { index, .. } => {
                        if let Some((pattern, sigs)) = r.patterns.get(index) {
                            pre.push(format!("In({})", names.expr(pattern)));
                            let mut vs = Vec::new();
                            vars_of(pattern, &mut vs);
                            for v in vs {
                                if !state.contains(&v) && !names.subst.contains_key(&v) {
                                    state.push(v);
                                }
                            }
                            for (sig, msg, pk) in sigs {
                                actions.push(format!(
                                    "Eq(verify({}, {}, {}), true)",
                                    names.var(sig),
                                    names.expr(msg),
                                    names.expr(pk)
                                ));
                            }
                        }
                    }
                    Step::New(n) => {
                        pre.push(format!("Fr(~{})", id(n)));
                        state.push(n.clone());
                    }
                    Step::Send { msg, .. } => post.push(format!("Out({})", names.expr(msg))),
                    Step::Begin { label, from, to, term } => actions.push(format!(
                        "Running_{label}({}, {}, {})",
                        agent_var(from),
                        agent_var(to),
                        names.expr(term)
                    )),
                    Step::End { label, from, to, term } => {
                        claims = true;
                        actions.push(format!(
                            "Commit_{label}({}, {}, {})",
                            agent_var(from),
                            agent_var(to),
                            names.expr(term)
                        ));
                    }
                    Step::Secret { term, .. } => {
                        claims = true;
                        actions.push(format!("Secret_{rn}({})", names.expr(term)));
                    }
                    _ => {}
                }
            }
            if claims {
                actions.extend(honest.iter().cloned());
            }
            let last = k + 1 == nseg;
            if last {
                actions.push(format!("Finish_{rn}()"));
                finishes.push(format!("Finish_{rn}"));
            } else {
                post.push(format!("St_{rn}_{}({})", k + 1, st(&state)));
            }
            let arrow = if actions.is_empty() { "-->".to_string() } else { format!("--[ {} ]->", actions.join(", ")) };
            let _ = writeln!(o, "rule {rn}_{k}:\n  [ {} ]\n{arrow}\n  [ {} ]\n", pre.join(", "), post.join(", "));
        }
        if r.steps.iter().any(|s| matches!(s, Step::Secret { .. })) {
            lemmas.push(format!(
                "lemma secrecy_{rn}:\n  \"All t #i. Secret_{rn}(t) @ #i ==>\n     not (Ex #j. K(t) @ #j)\n     | (Ex X #r. Reveal(X) @ #r & Honest(X) @ #i)\""
            ));
        }
        for s in &r.steps {
            if let Step::End { label, .. } = s {
                lemmas.push(format!(
                    "lemma injective_agreement_{label}:\n  \"All a b t #i. Commit_{label}(a, b, t) @ #i ==>\n     (Ex #j. Running_{label}(a, b, t) @ #j & #j < #i\n        & not (Ex a2 b2 #i2. Commit_{label}(a2, b2, t) @ #i2 & not (#i2 = #i)))\n     | (Ex X #r. Reveal(X) @ #r & Honest(X) @ #i)\""
                ));
            }
        }
    }
    let exec: Vec<String> = finishes.iter().enumerate().map(|(i, f)| format!("{f}() @ #t{i}")).collect();
    let binders: Vec<String> = (0..finishes.len()).map(|i| format!("#t{i}")).collect();
    let _ = writeln!(
        o,
        "lemma executable:\n  exists-trace \"Ex {}. {} & not (Ex X #r. Reveal(X) @ #r)\"\n",
        binders.join(" "),
        exec.join(" & ")
    );
    for l in lemmas {
        let _ = writeln!(o, "{l}\n");
    }
    let _ = writeln!(o, "end");
    o
}
