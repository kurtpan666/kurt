//! Planted errors: would the claim notice if the proof were wrong?
//!
//! A claim that still holds when a hop loses twice as much, or when one of
//! its own terms is taken away, says less about the proof than it seems to.
//! So every hop that costs something is made to cost twice as much, and every
//! term of the claim is removed in turn, and the check is run again.

use serde::Serialize;

use crate::check::{Analysis, dominates};
use crate::poly::Poly;

/// An error planted in the proof.
#[derive(Clone, Debug, Serialize)]
pub struct Planted {
    /// The statement the error was planted in.
    pub line: usize,
    pub error: String,
    /// Whether the check of the claim failed, as it should.
    pub noticed: bool,
    /// What an unnoticed error says about the claim.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meaning: Option<String>,
}

/// Plants errors in a proof whose claim holds. Without a claim, or with one
/// that fails anyway, there is nothing to learn.
pub fn plant(a: &Analysis) -> Vec<Planted> {
    let Some(claim) = a.claim.as_ref().filter(|c| dominates(c, &a.derived).0) else { return Vec::new() };
    let mut out = Vec::new();
    let costs = a
        .hop_bounds
        .iter()
        .map(|(i, b)| {
            let h = &a.spec.hops[*i];
            (h.line, format!("the hop {} -> {}", h.from, h.to), b)
        })
        .chain(a.final_poly.iter().filter_map(|b| {
            let f = a.spec.finals.last()?;
            Some((f.line, format!("the last game {}", f.game), b))
        }));
    for (line, name, bound) in costs.filter(|(_, _, b)| !b.is_zero()) {
        let Ok(worse) = bound.scale(a.factor).and_then(|b| a.derived.add(&b)) else { continue };
        let noticed = !dominates(claim, &worse).0;
        out.push(Planted {
            line,
            error: format!("{name} costs twice {bound}"),
            noticed,
            meaning: (!noticed)
                .then(|| format!("the claim leaves so much room that an error in {name} could hide in it")),
        });
    }
    let line = a.spec.claim.as_ref().map_or(a.spec.line, |c| c.1);
    if claim.terms.len() > 1 {
        for (m, q) in claim.terms.iter().filter(|(_, q)| q.is_positive()) {
            let Ok(term) = Poly::from_terms(vec![(m.clone(), *q)]) else { continue };
            let Ok(less) = claim.sub(&term) else { continue };
            let noticed = !dominates(&less, &a.derived).0;
            out.push(Planted {
                line,
                error: format!("the claim is short of {term}"),
                noticed,
                meaning: (!noticed).then(|| format!("the hops never need {term}: the claim holds without it")),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use crate::check::check_source;

    fn proof(claim: &str) -> String {
        format!(
            r#"proof p {{
  poly q
  bits n
  assume PRF
  game G0 "real"
  game G1 "random function"
  game G2 "fresh pad"
  hop G0 -> G1 : reduction PRF by B
  hop G1 -> G2 : bad q^2/2^n
  final G2 = 1/2
  advantage = |Pr[G0] - 1/2|
  claim {claim}
}}"#
        )
    }

    #[test]
    fn a_tight_claim_notices_every_error() {
        let r = check_source(&proof("Adv[PRF](B) + q^2/2^n")).unwrap().remove(0);
        assert_eq!(r.planted.len(), 4, "{:?}", r.planted);
        assert!(r.planted.iter().all(|p| p.noticed && p.meaning.is_none()), "{:?}", r.planted);
        assert_eq!(r.planted[0].line, 8);
        assert_eq!(r.planted[2].line, 12);
    }

    #[test]
    fn a_loose_claim_does_not() {
        let r = check_source(&proof("Adv[PRF](B) + 2*q^2/2^n + q/2^n")).unwrap().remove(0);
        let missed: Vec<&str> = r.planted.iter().filter(|p| !p.noticed).map(|p| p.error.as_str()).collect();
        assert_eq!(missed, ["the hop G1 -> G2 costs twice q^2/2^n", "the claim is short of q/2^n"], "{:?}", r.planted);
        assert!(r.planted.iter().filter(|p| !p.noticed).all(|p| p.meaning.is_some()));
    }

    #[test]
    fn a_failing_claim_is_not_tested() {
        let r = check_source(&proof("Adv[PRF](B)")).unwrap().remove(0);
        assert!(!r.claim.unwrap().holds && r.planted.is_empty());
    }
}
