//! Checking a game-hopping proof: chain the hops, add up their bounds,
//! compare with the claim, decide negligibility and evaluate concretely.

use std::collections::{BTreeSet, HashMap, VecDeque};

use serde::Serialize;

use crate::dsl::{Advantage, DslError, GameDecl, Justification, ProofSpec, Relation, parse_proofs};
use crate::export;
use crate::expr::{Assignment, Ast, Scope, eval_log2, eval_signed, parse, to_poly};
use crate::margins::{Margins, margins, problem_key};
use crate::planted::{Planted, plant};
use crate::poly::{Mono, Poly};
use crate::rational::Q;

#[derive(Clone, Debug, Serialize)]
pub struct Step {
    pub from: String,
    pub to: String,
    pub justification: String,
    pub bound: String,
    pub comment: Option<String>,
    /// The lemma behind the hop. Kurt adds up the bounds; it does not prove
    /// this.
    pub lemma: String,
    pub line: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Negligibility {
    Negligible,
    /// Negligible only under sub-exponential hardness (complexity leveraging).
    Conditional,
    NotNegligible,
}

#[derive(Clone, Debug, Serialize)]
pub struct TermInfo {
    pub term: String,
    pub negligibility: Negligibility,
    pub reason: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct ClaimCheck {
    pub claim: String,
    pub holds: bool,
    pub method: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub residual: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ConcreteReport {
    pub assignments: Vec<(String, String)>,
    /// log2 of the derived bound on the advantage.
    pub log2_bound: f64,
    /// −log2 of the bound (0 when the bound is vacuous).
    pub security_bits: f64,
    /// Each term's log2, largest first.
    pub terms: Vec<(String, f64)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub claim_log2: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Report {
    pub name: String,
    pub title: Option<String>,
    pub adversary: String,
    pub security: String,
    pub assumptions: Vec<String>,
    pub games: Vec<GameDecl>,
    pub chain: Vec<String>,
    pub steps: Vec<Step>,
    pub final_term: Option<String>,
    pub factor: String,
    pub derived: String,
    pub terms: Vec<TermInfo>,
    pub negligibility: Negligibility,
    pub claim: Option<ClaimCheck>,
    pub concrete: Option<ConcreteReport>,
    /// The security level, when the proof prices its problems.
    pub margins: Option<Margins>,
    /// Whether the claim notices errors planted in the proof.
    pub planted: Vec<Planted>,
    pub easycrypt: String,
    pub smtlib: Option<String>,
    pub warnings: Vec<String>,
}

/// The symbolic objects behind a report, used by the exporters.
#[derive(Clone, Debug)]
pub struct Analysis {
    pub spec: ProofSpec,
    pub chain: Vec<String>,
    pub hop_bounds: Vec<(usize, Poly)>,
    pub final_poly: Option<Poly>,
    pub factor: Q,
    pub derived: Poly,
    pub claim: Option<Poly>,
    pub bit_vars: BTreeSet<String>,
    pub poly_vars: BTreeSet<String>,
}

fn e(line: usize, message: impl Into<String>) -> DslError {
    DslError { line, message: message.into() }
}

/// Parses and checks every proof in `src`.
pub fn check_source(src: &str) -> Result<Vec<Report>, DslError> {
    parse_proofs(src)?.iter().map(check_proof).collect()
}

pub fn check_proof(spec: &ProofSpec) -> Result<Report, DslError> {
    let (analysis, mut warnings) = analyse(spec)?;
    let negl_terms = classify_terms(&analysis);
    let negligibility = if negl_terms.iter().any(|t| t.negligibility == Negligibility::NotNegligible) {
        Negligibility::NotNegligible
    } else if negl_terms.iter().any(|t| t.negligibility == Negligibility::Conditional) {
        Negligibility::Conditional
    } else {
        Negligibility::Negligible
    };

    let claim = analysis.claim.as_ref().map(|c| {
        let (holds, method, residual) = dominates(c, &analysis.derived);
        ClaimCheck { claim: c.to_string(), holds, method, residual }
    });
    if let Some(c) = &claim
        && !c.holds
    {
        warnings.push(
            "the claimed bound could not be shown to dominate the derived bound term by term; see the residual, or check it with an SMT solver".into(),
        );
    }

    let concrete = concrete(&analysis, &mut warnings);
    let margins = margins(&analysis, &mut warnings);

    let steps = analysis
        .hop_bounds
        .iter()
        .map(|(i, b)| {
            let h = &spec.hops[*i];
            Step {
                from: h.from.clone(),
                to: h.to.clone(),
                justification: describe(&h.justification),
                bound: b.to_string(),
                comment: h.comment.clone(),
                lemma: lemma(&h.from, &h.to, &h.justification),
                line: h.line,
            }
        })
        .collect();

    Ok(Report {
        name: spec.name.clone(),
        title: spec.title.clone(),
        adversary: spec.adversary.clone(),
        security: spec.security.clone(),
        assumptions: spec.assumptions.clone(),
        games: spec.games.clone(),
        chain: analysis.chain.clone(),
        steps,
        final_term: analysis.final_poly.as_ref().map(Poly::to_string),
        factor: analysis.factor.to_string(),
        derived: analysis.derived.to_string(),
        terms: negl_terms,
        negligibility,
        claim,
        concrete,
        margins,
        planted: plant(&analysis),
        easycrypt: export::easycrypt(&analysis),
        smtlib: analysis.claim.as_ref().and_then(|c| export::smtlib_claim(&analysis, c).ok()),
        warnings,
    })
}

fn describe(j: &Justification) -> String {
    match j {
        Justification::Identical => "identical games".into(),
        Justification::Reduction { assumption, adversary, times: None } => {
            format!("reduction {adversary} to {assumption}")
        }
        Justification::Reduction { assumption, adversary, times: Some(t) } => {
            format!("{t} hybrids, each a reduction {adversary} to {assumption}")
        }
        Justification::Bad { bound } => format!("identical until bad, Pr[bad] ≤ {bound}"),
        Justification::Statistical { bound } => format!("statistical distance ≤ {bound}"),
        Justification::Bound { bound } => format!("bounded by {bound}"),
    }
}

fn lemma(from: &str, to: &str, j: &Justification) -> String {
    match j {
        Justification::Identical => format!("{from} and {to} give the adversary exactly the same view"),
        Justification::Reduction { assumption, adversary, times: None } => {
            format!("if the adversary tells {from} from {to} with advantage ε, {adversary} breaks {assumption} with ε")
        }
        Justification::Reduction { assumption, adversary, times: Some(t) } => {
            format!(
                "if the adversary tells {from} from {to} with advantage ε, {adversary} breaks {assumption} with ε/({t})"
            )
        }
        Justification::Bad { bound } => {
            format!("{from} and {to} agree until a bad event, and the event has probability at most {bound}")
        }
        Justification::Statistical { bound } => {
            format!("no adversary, however powerful, tells {from} from {to} with more than {bound}")
        }
        Justification::Bound { bound } => format!("{from} and {to} differ by at most {bound}"),
    }
}

/// Builds the symbolic analysis of a proof.
pub fn analyse(spec: &ProofSpec) -> Result<(Analysis, Vec<String>), DslError> {
    let mut warnings = Vec::new();
    let mut bit_vars: BTreeSet<String> = spec.bit_vars.iter().cloned().collect();
    bit_vars.insert(spec.security.clone());
    let poly_vars: BTreeSet<String> = spec.poly_vars.iter().cloned().collect();
    let scope =
        Scope { vars: bit_vars.union(&poly_vars).cloned().collect(), default_adversary: spec.adversary.clone() };

    let games: HashMap<&str, &GameDecl> = spec.games.iter().map(|g| (g.id.as_str(), g)).collect();
    if games.len() != spec.games.len() {
        return Err(e(spec.line, "a game is declared twice"));
    }
    for h in &spec.hops {
        for g in [&h.from, &h.to] {
            if !games.contains_key(g.as_str()) {
                return Err(e(h.line, format!("game `{g}` is not declared")));
            }
        }
        if let Justification::Reduction { assumption, .. } = &h.justification
            && !spec.assumptions.contains(assumption)
        {
            warnings.push(format!(
                "line {}: `{assumption}` is used in a reduction but not declared with `assume`, so its advantage is not treated as negligible",
                h.line
            ));
        }
    }

    let decl = spec.advantage.as_ref().ok_or_else(|| e(spec.line, "missing `advantage = ...`"))?;
    let factor = Q::parse(&decl.factor).ok_or_else(|| e(decl.line, "advantage factor must be a number"))?;
    let (start, end) = match &decl.advantage {
        Advantage::Guess { game } | Advantage::Search { game } => {
            let fin = spec.finals.last().ok_or_else(|| e(decl.line, "missing `final G = ...` for the last game"))?;
            (game.clone(), fin.game.clone())
        }
        Advantage::Distance { a, b } => (a.clone(), b.clone()),
    };
    for g in [&start, &end] {
        if !games.contains_key(g.as_str()) {
            return Err(e(decl.line, format!("game `{g}` is not declared")));
        }
    }

    // Path from start to end through hops (in either direction).
    let (chain, hop_idx) = path(spec, &start, &end)
        .ok_or_else(|| e(decl.line, format!("no chain of hops connects `{start}` to `{end}`")))?;
    let used: BTreeSet<usize> = hop_idx.iter().copied().collect();
    for (i, h) in spec.hops.iter().enumerate() {
        if !used.contains(&i) {
            warnings.push(format!("line {}: hop {} -> {} is not on the chain and is ignored", h.line, h.from, h.to));
        }
    }

    let to_p = |a: &Ast, line: usize| to_poly(a, &scope).map_err(|err| e(line, err.to_string()));
    let mut hop_bounds = Vec::new();
    let mut total = Poly::zero();
    for &i in &hop_idx {
        let h = &spec.hops[i];
        let b = match &h.justification {
            Justification::Identical => Poly::zero(),
            Justification::Reduction { assumption, adversary, times } => {
                let adv =
                    to_p(&Ast::Adv { assumption: assumption.clone(), adversary: Some(adversary.clone()) }, h.line)?;
                match times {
                    Some(t) => to_p(t, h.line)?.mul(&adv).map_err(|x| e(h.line, x.to_string()))?,
                    None => adv,
                }
            }
            Justification::Bad { bound } | Justification::Statistical { bound } | Justification::Bound { bound } => {
                to_p(bound, h.line)?
            }
        };
        if b.terms.values().any(|q| q.is_negative()) && b.terms.values().all(|q| q.is_negative()) {
            return Err(e(h.line, "a hop bound must not be negative"));
        }
        total = total.add(&b).map_err(|x| e(h.line, x.to_string()))?;
        hop_bounds.push((i, b));
    }

    // Final game.
    let mut final_poly = None;
    match &decl.advantage {
        Advantage::Guess { .. } | Advantage::Search { .. } => {
            let fin = spec
                .finals
                .iter()
                .rev()
                .find(|f| f.game == end)
                .ok_or_else(|| e(decl.line, format!("missing `final {end} = ...`")))?;
            let v = to_p(&fin.value, fin.line)?;
            let term = match (&decl.advantage, fin.relation) {
                (Advantage::Guess { .. }, Relation::Eq) => {
                    let half = Poly::constant(Q::new(1, 2).map_err(|x| e(fin.line, x.to_string()))?)
                        .map_err(|x| e(fin.line, x.to_string()))?;
                    let d = v.sub(&half).map_err(|x| e(fin.line, x.to_string()))?;
                    if d.terms.values().all(|q| q.is_positive()) || d.is_zero() {
                        d
                    } else if d.terms.values().all(|q| q.is_negative()) {
                        d.neg()
                    } else {
                        return Err(e(fin.line, "cannot determine the sign of Pr[final] - 1/2"));
                    }
                }
                (Advantage::Guess { .. }, Relation::Le) => {
                    return Err(e(fin.line, "a bit-guessing advantage needs `final G = value`, not an upper bound"));
                }
                _ => v,
            };
            if !term.is_zero() {
                total = total.add(&term).map_err(|x| e(fin.line, x.to_string()))?;
            }
            final_poly = Some(term);
        }
        Advantage::Distance { .. } => {}
    }
    let derived = total.scale(factor).map_err(|x| e(decl.line, x.to_string()))?;
    let claim = match &spec.claim {
        Some((a, line)) => Some(to_p(a, *line)?),
        None => None,
    };

    Ok((
        Analysis { spec: spec.clone(), chain, hop_bounds, final_poly, factor, derived, claim, bit_vars, poly_vars },
        warnings,
    ))
}

fn path(spec: &ProofSpec, start: &str, end: &str) -> Option<(Vec<String>, Vec<usize>)> {
    if start == end {
        return Some((vec![start.to_string()], Vec::new()));
    }
    let mut prev: HashMap<String, (String, usize)> = HashMap::new();
    let mut q = VecDeque::from([start.to_string()]);
    let mut seen: BTreeSet<String> = BTreeSet::from([start.to_string()]);
    while let Some(g) = q.pop_front() {
        for (i, h) in spec.hops.iter().enumerate() {
            let next = if h.from == g {
                &h.to
            } else if h.to == g {
                &h.from
            } else {
                continue;
            };
            if seen.insert(next.clone()) {
                prev.insert(next.clone(), (g.clone(), i));
                if next == end {
                    let mut games = vec![end.to_string()];
                    let mut hops = Vec::new();
                    let mut cur = end.to_string();
                    while let Some((p, i)) = prev.get(&cur) {
                        hops.push(*i);
                        games.push(p.clone());
                        cur = p.clone();
                    }
                    games.reverse();
                    hops.reverse();
                    return Some((games, hops));
                }
                q.push_back(next.clone());
            }
        }
    }
    None
}

/// Checks claim ≥ derived for all variables ≥ 1 and advantages in [0, 1]:
/// every negative term of the difference must be covered by positive terms
/// that dominate it pointwise.
pub fn dominates(claim: &Poly, derived: &Poly) -> (bool, String, Option<String>) {
    let Ok(diff) = claim.sub(derived) else {
        return (false, "overflow".into(), None);
    };
    let mut pos: Vec<(Mono, Q)> =
        diff.terms.iter().filter(|(_, q)| q.is_positive()).map(|(m, q)| (m.clone(), *q)).collect();
    let neg: Vec<(Mono, Q)> =
        diff.terms.iter().filter(|(_, q)| q.is_negative()).map(|(m, q)| (m.clone(), q.neg())).collect();
    if neg.is_empty() {
        return (true, "coefficient-wise".into(), None);
    }
    let mut uncovered = Vec::new();
    for (m2, mut need) in neg {
        // Prefer exact matches, then the "smallest" dominating monomials.
        let mut order: Vec<usize> = (0..pos.len()).filter(|&i| pos[i].0.dominates(&m2)).collect();
        order.sort_by_key(|&i| if pos[i].0 == m2 { 0 } else { 1 });
        for i in order {
            if need.is_zero() {
                break;
            }
            let take = if pos[i].1 < need { pos[i].1 } else { need };
            pos[i].1 = pos[i].1.sub(take).unwrap_or(Q::ZERO);
            need = need.sub(take).unwrap_or(Q::ZERO);
        }
        if !need.is_zero() {
            uncovered.push((m2, need.neg()));
        }
    }
    if uncovered.is_empty() {
        (true, "term domination (variables ≥ 1, advantages ≤ 1)".into(), None)
    } else {
        let residual = Poly::from_terms(uncovered).map(|p| p.to_string()).ok();
        (false, "term domination".into(), residual)
    }
}

fn classify_terms(a: &Analysis) -> Vec<TermInfo> {
    a.derived
        .display_terms()
        .into_iter()
        .filter(|(_, q)| q.is_positive())
        .map(|(m, q)| {
            let one = Poly::from_terms(vec![(m.clone(), q)]).map(|p| p.to_string()).unwrap_or_default();
            let (negligibility, reason) = classify(a, &m);
            TermInfo { term: one, negligibility, reason }
        })
        .collect()
}

fn classify(a: &Analysis, m: &Mono) -> (Negligibility, String) {
    let growing: Vec<&String> =
        m.pow2.coeffs.iter().filter(|(v, c)| c.is_positive() && a.bit_vars.contains(*v)).map(|(v, _)| v).collect();
    let shrinking: Vec<&String> =
        m.pow2.coeffs.iter().filter(|(v, c)| c.is_negative() && a.bit_vars.contains(*v)).map(|(v, _)| v).collect();
    let unassumed: Vec<String> =
        m.advs.keys().filter(|x| !a.spec.assumptions.contains(&x.assumption)).map(|x| x.assumption.clone()).collect();
    let assumed: Vec<String> =
        m.advs.keys().filter(|x| a.spec.assumptions.contains(&x.assumption)).map(|x| x.to_string()).collect();
    let poly_note = if m.vars.values().any(|&e| e > 0) { " times a polynomial factor" } else { "" };
    if !assumed.is_empty() {
        if growing.is_empty() {
            return (
                Negligibility::Negligible,
                format!("{} is negligible by assumption{poly_note}", assumed.join(" · ")),
            );
        }
        return (
            Negligibility::Conditional,
            format!(
                "{} is multiplied by 2^{}: negligible only if the assumption holds with sub-exponential advantage (complexity leveraging)",
                assumed.join(" · "),
                growing.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("+")
            ),
        );
    }
    if !unassumed.is_empty() {
        return (
            Negligibility::NotNegligible,
            format!("{} is not covered by an `assume` declaration", unassumed.join(", ")),
        );
    }
    if !shrinking.is_empty() && growing.is_empty() {
        return (
            Negligibility::Negligible,
            format!(
                "decays as 2^-Θ({}){poly_note}",
                shrinking.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")
            ),
        );
    }
    (Negligibility::NotNegligible, "does not decay with the security parameter".into())
}

fn concrete(a: &Analysis, warnings: &mut Vec<String>) -> Option<ConcreteReport> {
    if a.spec.concrete.is_empty() {
        return None;
    }
    let mut asg = Assignment::default();
    let mut shown = Vec::new();
    for c in &a.spec.concrete {
        let target = c.target.trim();
        match eval_log2(&c.value, &asg) {
            Ok(v) if target.starts_with("Adv[") => {
                asg.advs.insert(problem_key(target), v);
            }
            Ok(v) => {
                asg.vars.insert(target.to_string(), v.exp2());
            }
            Err(err) => warnings.push(format!("line {}: {err}", c.line)),
        }
        shown.push((target.to_string(), c.value.to_string()));
    }
    // A priced problem gives way at the rate of the work stated. Without a
    // stated amount of work the level says what there is to say.
    if !a.spec.prices.is_empty() {
        let work = a.spec.work_vars.iter().filter_map(|v| asg.vars.get(v)).copied().fold(0.0, f64::max);
        if work <= 0.0 {
            return None;
        }
        for p in &a.spec.prices {
            if let (false, Ok(price)) = (asg.advs.contains_key(&p.target), eval_signed(&p.value, &asg)) {
                asg.advs.insert(p.target.clone(), work.log2() - price);
            }
        }
    } else if a.spec.work_vars.iter().any(|v| !asg.vars.contains_key(v)) {
        return None;
    }
    let eval = |p: &Poly, warnings: &mut Vec<String>| -> Option<(f64, Vec<(String, f64)>)> {
        let mut pos = Vec::new();
        let mut neg = Vec::new();
        let mut per = Vec::new();
        for (m, q) in &p.terms {
            let mut l = q.log2_abs();
            for (v, &e) in &m.vars {
                match asg.vars.get(v) {
                    Some(x) => l += e as f64 * x.log2(),
                    None => {
                        warnings.push(format!("no concrete value for `{v}`"));
                        return None;
                    }
                }
            }
            let mut exp = m.pow2.constant as f64;
            for (v, c) in &m.pow2.coeffs {
                match asg.vars.get(v) {
                    Some(x) => exp += c.to_f64() * x,
                    None => {
                        warnings.push(format!("no concrete value for `{v}`"));
                        return None;
                    }
                }
            }
            l += exp;
            for (adv, &e) in &m.advs {
                let key_full = format!("{}({})", adv.assumption, adv.adversary);
                let v = asg.advs.get(&key_full).or_else(|| asg.advs.get(&adv.assumption));
                match v {
                    Some(x) => l += e as f64 * x,
                    None => {
                        warnings.push(format!("no concrete value for Adv[{}]", adv.assumption));
                        return None;
                    }
                }
            }
            let label = Poly::from_terms(vec![(m.clone(), *q)]).map(|p| p.to_string()).unwrap_or_default();
            per.push((label, l));
            if q.is_negative() { neg.push(l) } else { pos.push(l) }
        }
        let lse = |xs: &[f64]| -> f64 {
            let mx = xs.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
            if mx == f64::NEG_INFINITY {
                return mx;
            }
            mx + xs.iter().map(|x| (x - mx).exp2()).sum::<f64>().log2()
        };
        let p_l = lse(&pos);
        let n_l = lse(&neg);
        let total = if n_l == f64::NEG_INFINITY || n_l < p_l - 60.0 {
            p_l
        } else if n_l < p_l {
            p_l + (1.0 - (n_l - p_l).exp2()).log2()
        } else {
            f64::NEG_INFINITY
        };
        per.sort_by(|a, b| b.1.total_cmp(&a.1));
        Some((total, per))
    };
    let (log2_bound, terms) = eval(&a.derived, warnings)?;
    let claim_log2 = a.claim.as_ref().and_then(|c| eval(c, warnings)).map(|x| x.0);
    Some(ConcreteReport {
        assignments: shown,
        log2_bound,
        security_bits: if log2_bound.is_finite() { (-log2_bound).max(0.0) } else { f64::INFINITY },
        terms,
        claim_log2,
    })
}

/// Convenience: parse a bound expression with the proof's variables.
pub fn parse_bound(a: &Analysis, src: &str) -> Result<Poly, String> {
    let scope =
        Scope { vars: a.bit_vars.union(&a.poly_vars).cloned().collect(), default_adversary: a.spec.adversary.clone() };
    let ast = parse(src).map_err(|x| x.to_string())?;
    to_poly(&ast, &scope).map_err(|x| x.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ELGAMAL: &str = r#"
proof elgamal {
  title "ElGamal is IND-CPA under DDH"
  assume DDH
  game G0 "IND-CPA game"
  game G1 "replace g^xy by g^z"
  game G2 "challenge independent of b"
  hop G0 -> G1 : reduction DDH by B
  hop G1 -> G2 : identical
  final G2 = 1/2
  advantage = |Pr[G0] - 1/2|
  claim Adv[DDH](B)
  concrete Adv[DDH] = 2^-128
}
"#;

    const PRF_ENC: &str = r#"
proof prf_enc {
  poly q
  bits n
  assume PRF
  game G0 "real: F_k(r) xor m_b for q queries"
  game G1 "F_k replaced by a random function"
  game G2 "a fresh random pad for the challenge"
  hop G0 -> G1 : reduction PRF by B
  hop G1 -> G2 : bad q*(q-1)/2^(n+1) "the challenge nonce repeats"
  final G2 = 1/2
  advantage = 2 * |Pr[G0] - 1/2|
  claim 2*Adv[PRF](B) + q^2/2^n
  concrete q = 2^32, n = 128, Adv[PRF] = 2^-100
}
"#;

    #[test]
    fn elgamal() {
        let r = check_source(ELGAMAL).unwrap().remove(0);
        assert_eq!(r.chain, vec!["G0", "G1", "G2"]);
        assert_eq!(r.derived, "Adv[DDH](B)");
        assert!(r.claim.as_ref().unwrap().holds);
        assert_eq!(r.negligibility, Negligibility::Negligible);
        let c = r.concrete.unwrap();
        assert!((c.security_bits - 128.0).abs() < 1e-9);
        assert!(r.easycrypt.contains("lemma hop_G0_G1"));
    }

    #[test]
    fn prf_encryption_birthday() {
        let r = check_source(PRF_ENC).unwrap().remove(0);
        assert_eq!(r.derived, "q^2/2^n + 2·Adv[PRF](B) - q/2^n");
        let c = r.claim.as_ref().unwrap();
        assert!(c.holds, "{c:?}");
        assert_eq!(r.negligibility, Negligibility::Negligible);
        let conc = r.concrete.unwrap();
        // q^2/2^n = 2^-64 dominates 2·2^-100.
        assert!((conc.security_bits - 64.0).abs() < 0.01, "{}", conc.security_bits);
        assert!(r.smtlib.unwrap().contains("(check-sat)"));
    }

    #[test]
    fn detects_wrong_claims_and_leveraging() {
        let src = PRF_ENC.replace("claim 2*Adv[PRF](B) + q^2/2^n", "claim Adv[PRF](B) + q^2/2^n");
        let r = check_source(&src).unwrap().remove(0);
        assert!(!r.claim.as_ref().unwrap().holds);
        assert!(r.claim.unwrap().residual.unwrap().contains("Adv[PRF](B)"));

        let src = r#"
proof leverage {
  bits n
  assume SelIBE
  game G0 "adaptive"
  game G1 "guess the identity"
  hop G0 -> G1 : reduction SelIBE by B times 2^n
  final G1 = 1/2
  advantage = |Pr[G0] - 1/2|
}
"#;
        let r = check_source(src).unwrap().remove(0);
        assert_eq!(r.negligibility, Negligibility::Conditional);
    }

    #[test]
    fn rejects_broken_chains() {
        let src = ELGAMAL.replace("hop G1 -> G2 : identical", "");
        assert!(check_source(&src).is_err());
    }
}
