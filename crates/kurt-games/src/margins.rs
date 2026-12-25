//! Concrete security as a level, a margin and an online error.
//!
//! Every hard problem gets a price λ in bits: work W spent on it succeeds
//! with probability at most W / 2^λ (the *linear rule*, an estimate and not a
//! theorem). With the prices put into the bound, and with the counts declared
//! by `work` growing as W grows, the *level* is the least log2(W / bound(W))
//! up to the work at which the bound reaches 1. What depends on neither a
//! problem nor such a count stays the same however much the attacker
//! computes; its sum is the *online error*, shown beside the level and never
//! mixed into it. The *margin* is the level minus the target.
//!
//! The method is that of the security analyses in Anthropic's crypto-notes
//! (note 000001, page "Margins").

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::check::Analysis;
use crate::expr::{Assignment, Ast, eval_log2, eval_signed};
use crate::poly::{AdvAtom, Mono, Poly};
use crate::rational::Q;

/// The level asked for when the proof names none.
pub const DEFAULT_TARGET: f64 = 128.0;

/// What the figures rest on, to be shown with them.
pub const PREMISE: &str = "An estimate: work W against a problem of price λ is taken to succeed with probability at most W/2^λ, and every reduction to run in about the time of the adversary.";

/// Parameters are searched up to this many bits.
const MAX_BITS: i64 = 1 << 16;

/// A term of the bound: at work W it is 2^offset · W^growth.
#[derive(Clone, Debug, Serialize)]
pub struct PricedTerm {
    pub term: String,
    pub offset: f64,
    pub growth: i32,
    /// log2 of the work at which this term alone reaches 1.
    pub level: f64,
    /// The problems it rests on; none for a search or a collision.
    pub problems: Vec<String>,
    /// How many bits of the problem's price the proof loses in this term.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub loss: Option<f64>,
    /// Whether the term decides the level.
    pub binds: bool,
    /// How many more bits this term could lose before it decided the level.
    pub reserve: f64,
}

/// A parameter that has to grow for the level to reach the target.
#[derive(Clone, Debug, Serialize)]
pub struct Need {
    /// A bit length, or the problem whose price has to rise.
    pub name: String,
    pub problem: bool,
    pub now: f64,
    pub needed: f64,
}

#[derive(Clone, Debug, Serialize)]
pub struct Margins {
    /// None when no term grows with the work: then only the online error counts.
    pub level: Option<f64>,
    pub target: f64,
    pub margin: Option<f64>,
    /// The terms that grow with the work, the deciding one first.
    pub terms: Vec<PricedTerm>,
    /// log2 of what does not depend on the work.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub online: Option<f64>,
    pub online_terms: Vec<(String, f64)>,
    /// The level of the claimed bound, when it differs from the derived one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub claim_level: Option<f64>,
    /// What has to grow for the target to be reached; empty when it is. All of
    /// these together are enough unless something is `stuck`.
    pub needs: Vec<Need>,
    /// Terms too large for the target that no parameter of the proof changes.
    pub stuck: Vec<String>,
    pub premise: &'static str,
}

/// The numbers a bound is evaluated with.
#[derive(Clone, Debug)]
struct Setting {
    values: Assignment,
    work: BTreeSet<String>,
    /// problem, or `problem(adversary)` → its price in bits
    prices: BTreeMap<String, f64>,
}

impl Setting {
    fn price(&self, a: &AdvAtom) -> Option<f64> {
        self.prices
            .get(&format!("{}({})", a.assumption, a.adversary))
            .or_else(|| self.prices.get(&a.assumption))
            .copied()
    }

    /// (offset, growth) of a term with a positive coefficient.
    fn line(&self, m: &Mono, q: Q) -> Result<(f64, i32), String> {
        let value = |v: &String| {
            self.values.vars.get(v).copied().ok_or_else(|| format!("`{v}` has no value: add it to `concrete`"))
        };
        let (mut offset, mut growth) = (q.log2_abs() + m.pow2.constant as f64, 0);
        for (v, &e) in &m.vars {
            if self.work.contains(v) {
                growth += e;
            } else {
                offset += f64::from(e) * value(v)?.log2();
            }
        }
        for (v, c) in &m.pow2.coeffs {
            if self.work.contains(v) {
                return Err(format!("`{v}` grows with the work and stands in an exponent"));
            }
            offset += c.to_f64() * value(v)?;
        }
        for (a, &e) in &m.advs {
            let price = self
                .price(a)
                .ok_or_else(|| format!("{} has no price: add `price {} = 128`", a.assumption, a.assumption))?;
            growth += e as i32;
            offset -= f64::from(e) * price;
        }
        Ok((offset, growth))
    }

    /// The terms of a bound. What it subtracts is left out, which can only
    /// make the bound larger.
    fn lines(&self, p: &Poly) -> Result<Vec<(Mono, Q, f64, i32)>, String> {
        p.display_terms()
            .into_iter()
            .filter(|(_, q)| q.is_positive())
            .map(|(m, q)| self.line(&m, q).map(|(offset, growth)| (m, q, offset, growth)))
            .collect()
    }

    fn level(&self, p: &Poly) -> Result<Option<f64>, String> {
        let growing: Vec<(f64, i32)> = self.lines(p)?.into_iter().filter(|l| l.3 > 0).map(|l| (l.2, l.3)).collect();
        Ok(work_to_one(&growing))
    }
}

/// log2 of the work at which Σ 2^(offset + growth·w) reaches 1. The terms
/// grow at least as fast as the work, so W / bound(W) is least there, and
/// its logarithm is the same number.
fn work_to_one(terms: &[(f64, i32)]) -> Option<f64> {
    let at = |w: f64| terms.iter().map(|(o, g)| (o + f64::from(*g) * w).exp2()).sum::<f64>();
    let mut hi = terms.iter().map(|(o, g)| -o / f64::from(*g)).fold(f64::INFINITY, f64::min);
    if terms.is_empty() {
        return None;
    }
    if at(0.0) >= 1.0 {
        return Some(0.0);
    }
    let mut lo = 0.0;
    for _ in 0..100 {
        let mid = (lo + hi) / 2.0;
        if at(mid) < 1.0 { lo = mid } else { hi = mid }
    }
    Some(hi)
}

fn log_sum(xs: impl Iterator<Item = f64> + Clone) -> f64 {
    let top = xs.clone().fold(f64::NEG_INFINITY, f64::max);
    if top.is_finite() { top + xs.map(|x| (x - top).exp2()).sum::<f64>().log2() } else { top }
}

fn mentions(a: &Ast, v: &str) -> bool {
    match a {
        Ast::Var { name } => name == v,
        Ast::Num { .. } | Ast::Adv { .. } | Ast::Prob { .. } => false,
        Ast::Neg { arg } | Ast::Abs { arg } => mentions(arg, v),
        Ast::Add { lhs, rhs } | Ast::Sub { lhs, rhs } | Ast::Mul { lhs, rhs } | Ast::Div { lhs, rhs } => {
            mentions(lhs, v) || mentions(rhs, v)
        }
        Ast::Pow { base, exp } => mentions(base, v) || mentions(exp, v),
    }
}

/// The name a price or a value is kept under: `X` or `X(B)`, written with or
/// without `Adv[…]`.
pub(crate) fn problem_key(target: &str) -> String {
    let t = target.trim();
    match t.strip_prefix("Adv[") {
        Some(rest) => rest.replacen(']', "", 1),
        None => t.to_string(),
    }
}

/// The setting the proof describes, with one parameter replaced by `change`.
fn setting(a: &Analysis, change: Option<(&str, f64)>) -> Result<Setting, String> {
    let mut values = Assignment::default();
    for c in a.spec.concrete.iter().filter(|c| !c.target.starts_with("Adv[")) {
        let v = match change {
            Some((name, x)) if name == c.target => x,
            _ => eval_log2(&c.value, &values).map_err(|e| format!("line {}: {e}", c.line))?.exp2(),
        };
        values.vars.insert(c.target.clone(), v);
    }
    let mut prices = BTreeMap::new();
    for p in &a.spec.prices {
        let v = match change {
            Some((name, x)) if name == p.target => x,
            _ => eval_signed(&p.value, &values).map_err(|e| format!("line {}: {e}", p.line))?,
        };
        prices.insert(p.target.clone(), v);
    }
    Ok(Setting { values, work: a.spec.work_vars.iter().cloned().collect(), prices })
}

/// Evaluates the bound of a proof that states prices or counts that grow
/// with the work. What is missing is said in `warnings`.
pub fn margins(a: &Analysis, warnings: &mut Vec<String>) -> Option<Margins> {
    if a.spec.prices.is_empty() && a.spec.work_vars.is_empty() {
        return None;
    }
    let found = evaluate(a);
    if let Err(e) = &found {
        warnings.push(format!("the security level cannot be computed: {e}"));
    }
    found.ok()
}

fn evaluate(a: &Analysis) -> Result<Margins, String> {
    let s = setting(a, None)?;
    let target = match &a.spec.target {
        Some((t, line)) => eval_signed(t, &s.values).map_err(|e| format!("line {line}: {e}"))?,
        None => DEFAULT_TARGET,
    };
    let lines = s.lines(&a.derived)?;
    let name = |m: &Mono, q: Q| Poly::from_terms(vec![(m.clone(), q)]).map(|p| p.to_string()).unwrap_or_default();

    let growing: Vec<&(Mono, Q, f64, i32)> = lines.iter().filter(|l| l.3 > 0).collect();
    let level = work_to_one(&growing.iter().map(|l| (l.2, l.3)).collect::<Vec<_>>());
    let mut terms: Vec<PricedTerm> = growing
        .iter()
        .map(|(m, q, offset, growth)| {
            let price = match m.advs.iter().next() {
                Some((adv, 1)) if *growth == 1 => s.price(adv),
                _ => None,
            };
            PricedTerm {
                term: name(m, *q),
                offset: *offset,
                growth: *growth,
                level: (-offset / f64::from(*growth)).max(0.0),
                problems: m.advs.keys().map(|x| x.assumption.clone()).collect::<BTreeSet<_>>().into_iter().collect(),
                loss: price.map(|p| offset + p),
                binds: false,
                reserve: 0.0,
            }
        })
        .collect();
    terms.sort_by(|x, y| x.level.total_cmp(&y.level));
    if let Some(least) = terms.first().map(|t| t.level) {
        for t in &mut terms {
            t.reserve = (t.level - least) * f64::from(t.growth);
            t.binds = t.reserve < 1e-6;
        }
    }

    let mut online_terms: Vec<(String, f64)> =
        lines.iter().filter(|l| l.3 <= 0).map(|(m, q, offset, _)| (name(m, *q), *offset)).collect();
    online_terms.sort_by(|x, y| y.1.total_cmp(&x.1));
    let online = (!online_terms.is_empty()).then(|| log_sum(online_terms.iter().map(|t| t.1)));

    let claim_level = match &a.claim {
        Some(c) => s.level(c).ok().flatten().filter(|c| level.is_none_or(|l| (l - c).abs() > 0.05)),
        None => None,
    };
    let (needs, stuck) =
        if level.is_some_and(|l| l + 1e-6 < target) { needs(a, target)? } else { (Vec::new(), Vec::new()) };
    Ok(Margins {
        level,
        target,
        margin: level.map(|l| l - target),
        terms,
        online,
        online_terms,
        claim_level,
        needs,
        stuck,
        premise: PREMISE,
    })
}

/// The least value of each parameter at which every term it appears in is at
/// most 1/n at the target work, n being the number of growing terms: together
/// they are then at most 1. Also the terms no parameter makes small enough.
fn needs(a: &Analysis, target: f64) -> Result<(Vec<Need>, Vec<String>), String> {
    let now = setting(a, None)?;
    let growing: Vec<(Mono, Q, f64, i32)> = now.lines(&a.derived)?.into_iter().filter(|l| l.3 > 0).collect();
    let share = (growing.len().max(1) as f64).log2();
    let mut unknowns: Vec<(String, bool)> = Vec::new();
    for p in a.spec.prices.iter().filter(|p| matches!(p.value, Ast::Num { .. })) {
        unknowns.push((p.target.clone(), true));
    }
    for c in a.spec.concrete.iter().filter(|c| a.bit_vars.contains(&c.target)) {
        unknowns.push((c.target.clone(), false));
    }
    let touches = |m: &Mono, name: &str| {
        m.pow2.coeffs.contains_key(name)
            || m.advs.keys().any(|x| {
                let own = [format!("{}({})", x.assumption, x.adversary), x.assumption.clone()];
                a.spec.prices.iter().any(|p| own.contains(&p.target) && (p.target == name || mentions(&p.value, name)))
            })
    };
    let mut out = Vec::new();
    for (name, problem) in unknowns {
        let enough = |x: i64| -> Result<bool, String> {
            let s = setting(a, Some((&name, x as f64)))?;
            Ok(s.lines(&a.derived)?
                .iter()
                .filter(|l| l.3 > 0 && touches(&l.0, &name))
                .all(|l| l.2 + f64::from(l.3) * target + share <= 1e-6))
        };
        let current = if problem { now.prices.get(&name) } else { now.values.vars.get(&name) }.copied().unwrap_or(0.0);
        if enough(current.floor() as i64)? {
            continue;
        }
        let mut hi = 1i64;
        while hi < MAX_BITS && !enough(hi)? {
            hi *= 2;
        }
        if !enough(hi)? {
            continue;
        }
        let mut lo = hi / 2;
        while lo + 1 < hi {
            let mid = (lo + hi) / 2;
            if enough(mid)? { hi = mid } else { lo = mid }
        }
        out.push(Need { name, problem, now: current, needed: hi as f64 });
    }
    let stuck = growing
        .iter()
        .filter(|l| l.2 + f64::from(l.3) * target > 1e-6 && !out.iter().any(|n| touches(&l.0, &n.name)))
        .filter_map(|l| Poly::from_terms(vec![(l.0.clone(), l.1)]).ok())
        .map(|p| p.to_string())
        .collect();
    Ok((out, stuck))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use crate::check::{Report, check_source};

    fn report(src: &str) -> Report {
        check_source(src).unwrap().remove(0)
    }

    fn proof(statements: &str) -> String {
        format!(
            "proof p {{\n poly q\n work h\n bits n\n assume DL, PRF\n game G0 \"real\"\n game G1 \"hybrid\"\n game G2 \"ideal\"\n{statements}\n final G2 = 0\n advantage = Pr[G0]\n}}"
        )
    }

    #[test]
    fn a_collision_costs_half_the_bits() {
        let r =
            report(&proof(" hop G0 -> G1 : bad h^2/2^n\n hop G1 -> G2 : identical\n concrete n = 256\n target 128"));
        let m = r.margins.unwrap();
        assert!((m.level.unwrap() - 128.0).abs() < 1e-6, "{m:?}");
        assert!(m.margin.unwrap().abs() < 1e-6 && m.needs.is_empty() && m.online.is_none());
        assert!(m.terms[0].problems.is_empty() && m.terms[0].loss.is_none() && m.terms[0].growth == 2);
    }

    #[test]
    fn the_loss_of_a_reduction_comes_off_the_price() {
        // The q signing queries lose 2^40; the attacker's hash calls lose nothing.
        let r = report(&proof(
            " hop G0 -> G1 : reduction DL by B times q\n hop G1 -> G2 : bad q^2/2^n + h/2^n\n price DL = 128\n concrete q = 2^40, n = 256",
        ));
        let m = r.margins.unwrap();
        assert!((m.level.unwrap() - 88.0).abs() < 1e-6, "{m:?}");
        let t = &m.terms[0];
        assert!(t.binds && t.problems == ["DL"] && (t.loss.unwrap() - 40.0).abs() < 1e-9);
        assert!((m.terms[1].level - 256.0).abs() < 1e-9 && (m.terms[1].reserve - 168.0).abs() < 1e-9);
        // The birthday term in the signatures does not grow with the work.
        assert!((m.online.unwrap() + 176.0).abs() < 1e-9 && m.online_terms.len() == 1);
        // Two growing terms: one bit to share between them. n is long enough.
        assert_eq!(m.needs.len(), 1);
        assert!(m.needs[0].problem && m.needs[0].name == "DL");
        assert_eq!(m.needs[0].needed, 169.0);
        // The needed value does what it says.
        let r = report(&proof(
            " hop G0 -> G1 : reduction DL by B times q\n hop G1 -> G2 : bad q^2/2^n + h/2^n\n price DL = 169\n concrete q = 2^40, n = 256",
        ));
        assert!(r.margins.unwrap().margin.unwrap() >= 0.0);
    }

    #[test]
    fn a_price_may_depend_on_a_length() {
        // A group of n bits costs n/2 bits; the target 128 plus 2^30 lost.
        let src = proof(
            " hop G0 -> G1 : reduction DL by B times q\n hop G1 -> G2 : identical\n price DL = n/2\n concrete q = 2^30, n = 256\n target 128",
        );
        let m = report(&src).margins.unwrap();
        assert!((m.level.unwrap() - 98.0).abs() < 1e-6);
        assert_eq!(m.needs.len(), 1);
        assert!(!m.needs[0].problem && m.needs[0].name == "n" && m.needs[0].now == 256.0);
        assert_eq!(m.needs[0].needed, 316.0);
        assert!((report(&src.replace("n = 256", "n = 316")).margins.unwrap().level.unwrap() - 128.0).abs() < 1e-6);
    }

    #[test]
    fn what_no_work_changes_is_not_in_the_level() {
        let m = report(&proof(" hop G0 -> G1 : bad q^2/2^n\n hop G1 -> G2 : identical\n concrete q = 2^32, n = 128"))
            .margins
            .unwrap();
        assert!(m.level.is_none() && m.margin.is_none() && m.terms.is_empty());
        assert!((m.online.unwrap() + 64.0).abs() < 1e-9);
    }

    #[test]
    fn missing_numbers_are_named() {
        let r = report(&proof(
            " hop G0 -> G1 : reduction PRF by B times q\n hop G1 -> G2 : identical\n price DL = 128\n concrete q = 2^3",
        ));
        assert!(r.margins.is_none());
        assert!(r.warnings.iter().any(|w| w.contains("price PRF = 128")), "{:?}", r.warnings);
        let r =
            report(&proof(" hop G0 -> G1 : reduction PRF by B times q\n hop G1 -> G2 : identical\n price PRF = 128"));
        assert!(r.warnings.iter().any(|w| w.contains("`q` has no value")), "{:?}", r.warnings);
        // A proof that asks for no level is not lectured about it.
        let quiet = proof(" hop G0 -> G1 : reduction PRF by B\n hop G1 -> G2 : identical").replace(" work h\n", "");
        let r = report(&quiet);
        assert!(r.margins.is_none() && r.warnings.is_empty(), "{:?}", r.warnings);
    }

    #[test]
    fn a_length_that_costs_security_is_not_offered() {
        // Guessing an n-bit identity: a longer identity only makes it worse.
        let r = report(&proof(
            " hop G0 -> G1 : reduction DL by B times 2^n\n hop G1 -> G2 : identical\n price DL = 128\n concrete n = 64",
        ));
        let m = r.margins.unwrap();
        assert_eq!(m.needs.len(), 1);
        assert!(m.needs[0].problem && m.needs[0].needed == 192.0 && m.stuck.is_empty());
    }

    #[test]
    fn a_term_without_parameters_cannot_be_repaired() {
        let r = report(&proof(
            " hop G0 -> G1 : bad h/2^20\n hop G1 -> G2 : reduction DL by B\n price DL = 128\n concrete n = 128",
        ));
        let m = r.margins.unwrap();
        assert!((m.level.unwrap() - 20.0).abs() < 1e-3, "{m:?}");
        assert!(m.terms[0].binds && m.terms[0].problems.is_empty());
        assert_eq!(m.stuck, ["h/2^20"]);
    }
}
