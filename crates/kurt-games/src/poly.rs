//! Symbolic advantage expressions.
//!
//! A bound is a finite sum of monomials c · Π v^e · 2^(L) · Π Adv[X](B)^k where
//! v ranges over declared quantities (all ≥ 1), L is a linear form over them
//! with an integer constant, and Adv atoms lie in [0, 1]. Coefficients are kept
//! with odd numerator and denominator, all powers of two being moved into L,
//! so that equal values have equal representations.

use std::collections::BTreeMap;
use std::fmt;

use crate::rational::{Overflow, Q};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PolyError {
    #[error(transparent)]
    Overflow(#[from] Overflow),
    #[error("{0}")]
    Unsupported(String),
}

/// An exponent of 2: Σ c_v · v + k.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Lin {
    pub coeffs: BTreeMap<String, Q>,
    pub constant: i64,
}

impl Lin {
    pub fn constant(k: i64) -> Lin {
        Lin { coeffs: BTreeMap::new(), constant: k }
    }

    pub fn is_zero(&self) -> bool {
        self.coeffs.is_empty() && self.constant == 0
    }

    pub fn add(&self, o: &Lin) -> Result<Lin, PolyError> {
        let mut coeffs = self.coeffs.clone();
        for (v, c) in &o.coeffs {
            let e = coeffs.entry(v.clone()).or_insert(Q::ZERO);
            *e = e.add(*c)?;
            if e.is_zero() {
                coeffs.remove(v);
            }
        }
        Ok(Lin { coeffs, constant: self.constant.checked_add(o.constant).ok_or(PolyError::Overflow(Overflow))? })
    }

    pub fn neg(&self) -> Lin {
        Lin { coeffs: self.coeffs.iter().map(|(k, v)| (k.clone(), v.neg())).collect(), constant: -self.constant }
    }

    pub fn scale(&self, k: i64) -> Result<Lin, PolyError> {
        let mut coeffs = BTreeMap::new();
        for (v, c) in &self.coeffs {
            let s = c.mul(Q::int(k as i128))?;
            if !s.is_zero() {
                coeffs.insert(v.clone(), s);
            }
        }
        Ok(Lin { coeffs, constant: self.constant.checked_mul(k).ok_or(PolyError::Overflow(Overflow))? })
    }

    fn fmt_exp(&self) -> String {
        let mut parts = Vec::new();
        for (v, c) in &self.coeffs {
            parts.push(if *c == Q::ONE {
                v.clone()
            } else if *c == Q::int(-1) {
                format!("-{v}")
            } else {
                format!("{c}{v}")
            });
        }
        if self.constant != 0 || parts.is_empty() {
            parts.push(self.constant.to_string());
        }
        let s = parts.join("+").replace("+-", "-");
        if parts.len() > 1 { format!("({s})") } else { s }
    }
}

/// An advantage atom Adv[assumption](adversary).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AdvAtom {
    pub assumption: String,
    pub adversary: String,
}

impl fmt::Display for AdvAtom {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Adv[{}]({})", self.assumption, self.adversary)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Mono {
    pub vars: BTreeMap<String, i32>,
    pub pow2: Lin,
    pub advs: BTreeMap<AdvAtom, u32>,
}

impl Mono {
    pub fn one() -> Mono {
        Mono::default()
    }

    pub fn var(v: &str) -> Mono {
        let mut m = Mono::default();
        m.vars.insert(v.to_string(), 1);
        m
    }

    pub fn adv(a: AdvAtom) -> Mono {
        let mut m = Mono::default();
        m.advs.insert(a, 1);
        m
    }

    pub fn mul(&self, o: &Mono) -> Result<Mono, PolyError> {
        let mut vars = self.vars.clone();
        for (v, e) in &o.vars {
            let x = vars.entry(v.clone()).or_insert(0);
            *x += e;
            if *x == 0 {
                vars.remove(v);
            }
        }
        let mut advs = self.advs.clone();
        for (a, e) in &o.advs {
            *advs.entry(a.clone()).or_insert(0) += e;
        }
        Ok(Mono { vars, pow2: self.pow2.add(&o.pow2)?, advs })
    }

    pub fn inverse(&self) -> Result<Mono, PolyError> {
        if !self.advs.is_empty() {
            return Err(PolyError::Unsupported("cannot divide by an advantage term".into()));
        }
        Ok(Mono {
            vars: self.vars.iter().map(|(k, v)| (k.clone(), -v)).collect(),
            pow2: self.pow2.neg(),
            advs: BTreeMap::new(),
        })
    }

    pub fn is_one(&self) -> bool {
        self.vars.is_empty() && self.pow2.is_zero() && self.advs.is_empty()
    }

    /// m1 ≥ m2 for every assignment with variables ≥ 1 and Adv ∈ [0, 1].
    pub fn dominates(&self, o: &Mono) -> bool {
        // Advantage factors make a term smaller, so self may only have
        // fewer (or equal) of each.
        for (a, &e) in &self.advs {
            if o.advs.get(a).copied().unwrap_or(0) < e {
                return false;
            }
        }
        let mut names: Vec<&String> = self.vars.keys().chain(o.vars.keys()).collect();
        names.sort();
        names.dedup();
        for v in names {
            if self.vars.get(v).copied().unwrap_or(0) < o.vars.get(v).copied().unwrap_or(0) {
                return false;
            }
        }
        // 2^(L1 - L2) ≥ 1 for all variables ≥ 1.
        let d = self.pow2.add(&o.pow2.neg());
        let Ok(d) = d else { return false };
        if d.coeffs.values().any(|c| c.is_negative()) {
            return false;
        }
        let mut at_one = Q::int(d.constant as i128);
        for c in d.coeffs.values() {
            match at_one.add(*c) {
                Ok(s) => at_one = s,
                Err(_) => return false,
            }
        }
        !at_one.is_negative()
    }
}

impl fmt::Display for Mono {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut num = Vec::new();
        let mut den = Vec::new();
        for (v, &e) in &self.vars {
            let (list, e) = if e > 0 { (&mut num, e) } else { (&mut den, -e) };
            list.push(if e == 1 { v.clone() } else { format!("{v}^{e}") });
        }
        for (a, &e) in &self.advs {
            num.push(if e == 1 { a.to_string() } else { format!("{a}^{e}") });
        }
        if !self.pow2.is_zero() {
            let all_nonpositive = self.pow2.coeffs.values().all(|c| !c.is_positive()) && self.pow2.constant <= 0;
            if all_nonpositive {
                den.push(format!("2^{}", self.pow2.neg().fmt_exp()));
            } else {
                num.push(format!("2^{}", self.pow2.fmt_exp()));
            }
        }
        let n = if num.is_empty() { "1".to_string() } else { num.join("·") };
        if den.is_empty() {
            write!(f, "{n}")
        } else if den.len() == 1 {
            write!(f, "{n}/{}", den[0])
        } else {
            write!(f, "{n}/({})", den.join("·"))
        }
    }
}

/// A polynomial bound: monomial → coefficient (odd/odd, nonzero).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Poly {
    pub terms: BTreeMap<Mono, Q>,
}

impl Poly {
    pub fn zero() -> Poly {
        Poly::default()
    }

    pub fn constant(q: Q) -> Result<Poly, PolyError> {
        Poly::from_terms(vec![(Mono::one(), q)])
    }

    pub fn mono(m: Mono) -> Poly {
        let mut terms = BTreeMap::new();
        terms.insert(m, Q::ONE);
        Poly { terms }
    }

    pub fn is_zero(&self) -> bool {
        self.terms.is_empty()
    }

    /// Builds a canonical polynomial from arbitrary (monomial, coefficient)
    /// pairs, moving powers of two into the monomials.
    pub fn from_terms(items: Vec<(Mono, Q)>) -> Result<Poly, PolyError> {
        let mut work = items;
        loop {
            let mut acc: BTreeMap<Mono, Q> = BTreeMap::new();
            for (m, q) in work {
                if q.is_zero() {
                    continue;
                }
                let (odd, k) = q.split_pow2();
                let mut m = m;
                if k != 0 {
                    m.pow2 = m.pow2.add(&Lin::constant(k))?;
                }
                let e = acc.entry(m).or_insert(Q::ZERO);
                *e = e.add(odd)?;
            }
            let unstable = acc.values().any(|q| !q.is_zero() && q.split_pow2().1 != 0);
            let next: Vec<(Mono, Q)> = acc.into_iter().filter(|(_, q)| !q.is_zero()).collect();
            if !unstable {
                return Ok(Poly { terms: next.into_iter().collect() });
            }
            work = next;
        }
    }

    pub fn add(&self, o: &Poly) -> Result<Poly, PolyError> {
        Poly::from_terms(self.terms.iter().chain(o.terms.iter()).map(|(m, q)| (m.clone(), *q)).collect())
    }

    pub fn neg(&self) -> Poly {
        Poly { terms: self.terms.iter().map(|(m, q)| (m.clone(), q.neg())).collect() }
    }

    pub fn sub(&self, o: &Poly) -> Result<Poly, PolyError> {
        self.add(&o.neg())
    }

    pub fn mul(&self, o: &Poly) -> Result<Poly, PolyError> {
        let mut items = Vec::new();
        for (m1, q1) in &self.terms {
            for (m2, q2) in &o.terms {
                items.push((m1.mul(m2)?, q1.mul(*q2)?));
            }
        }
        Poly::from_terms(items)
    }

    pub fn scale(&self, q: Q) -> Result<Poly, PolyError> {
        self.mul(&Poly::constant(q)?)
    }

    /// Division by a single monomial (with coefficient).
    pub fn div(&self, o: &Poly) -> Result<Poly, PolyError> {
        if o.terms.len() != 1 {
            return Err(PolyError::Unsupported(
                "division is only supported by a single term; bound the denominator first".into(),
            ));
        }
        let (m, q) = o.terms.iter().next().ok_or_else(|| PolyError::Unsupported("division by zero".into()))?;
        let inv = Poly::from_terms(vec![(m.inverse()?, q.recip()?)])?;
        self.mul(&inv)
    }

    pub fn pow(&self, k: i64) -> Result<Poly, PolyError> {
        if k < 0 {
            return Poly::constant(Q::ONE)?.div(&self.pow(-k)?);
        }
        let mut acc = Poly::constant(Q::ONE)?;
        for _ in 0..k {
            acc = acc.mul(self)?;
        }
        Ok(acc)
    }

    /// If the polynomial is a single nonzero constant, returns it.
    pub fn as_constant(&self) -> Option<Q> {
        match self.terms.len() {
            0 => Some(Q::ZERO),
            1 => {
                let (m, q) = self.terms.iter().next()?;
                if m.vars.is_empty() && m.advs.is_empty() && m.pow2.coeffs.is_empty() {
                    let k = m.pow2.constant;
                    if k.abs() > 100 {
                        return None;
                    }
                    let p = Q::int(1i128 << k.unsigned_abs());
                    if k >= 0 { q.mul(p).ok() } else { q.div(p).ok() }
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// The exponent of 2 as a linear form, if the polynomial is a pure power
    /// of two times 1.
    pub fn as_lin(&self) -> Option<Lin> {
        let (m, q) = self.terms.iter().next()?;
        if self.terms.len() == 1 && *q == Q::ONE && m.vars.is_empty() && m.advs.is_empty() {
            Some(m.pow2.clone())
        } else {
            None
        }
    }
}

impl Poly {
    /// Terms in display order: positive before negative, then higher degree,
    /// advantage terms and larger powers of two first. Small constant powers
    /// of two are folded back into the coefficient, but h/2^20 stays as it is.
    pub fn display_terms(&self) -> Vec<(Mono, Q)> {
        let mut items: Vec<(Mono, Q)> = self
            .terms
            .iter()
            .map(|(m, q)| {
                let k = m.pow2.constant;
                let least = if m.vars.is_empty() && m.advs.is_empty() { -20 } else { -6 };
                if m.pow2.coeffs.is_empty() && k != 0 && (least..=20).contains(&k) {
                    let p = Q::int(1i128 << k.unsigned_abs());
                    let folded = if k > 0 { q.mul(p) } else { q.div(p) };
                    if let Ok(c) = folded {
                        let mut m2 = m.clone();
                        m2.pow2 = Lin::default();
                        return (m2, c);
                    }
                }
                (m.clone(), *q)
            })
            .collect();
        items.sort_by_key(|(m, q)| {
            let degree: i32 = m.vars.values().sum();
            let pow: Q = m.pow2.coeffs.values().fold(Q::int(m.pow2.constant as i128), |a, c| a.add(*c).unwrap_or(a));
            (
                q.is_negative(),
                std::cmp::Reverse(degree),
                std::cmp::Reverse(m.advs.len()),
                std::cmp::Reverse(pow),
                m.clone(),
            )
        });
        items
    }
}

impl fmt::Display for Poly {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.terms.is_empty() {
            return write!(f, "0");
        }
        let mut first = true;
        for (m, q) in &self.display_terms() {
            let neg = q.is_negative();
            let a = q.abs();
            let body = if m.is_one() {
                a.to_string()
            } else if a == Q::ONE {
                m.to_string()
            } else if a.is_integer() {
                format!("{a}·{m}")
            } else {
                format!("({a})·{m}")
            };
            if first {
                if neg {
                    write!(f, "-")?;
                }
                write!(f, "{body}")?;
                first = false;
            } else {
                write!(f, " {} {body}", if neg { "-" } else { "+" })?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pow2(v: &str, c: i128, k: i64) -> Poly {
        let mut m = Mono::one();
        m.pow2.coeffs.insert(v.into(), Q::int(c));
        m.pow2.constant = k;
        Poly::mono(m)
    }

    #[test]
    fn canonical_forms() {
        // 1/2 · 2^-n == 2^-(n+1)
        let a = Poly::constant(Q::new(1, 2).unwrap()).unwrap().mul(&pow2("n", -1, 0)).unwrap();
        let b = pow2("n", -1, -1);
        assert_eq!(a, b);
        // q·q/2^n - q^2/2^n == 0
        let q = Poly::mono(Mono::var("q"));
        let t = q.mul(&q).unwrap().mul(&pow2("n", -1, 0)).unwrap();
        assert!(t.sub(&t).unwrap().is_zero());
        assert_eq!(t.to_string(), "q^2/2^n");
    }

    #[test]
    fn domination() {
        let mut big = Mono::var("q");
        big.vars.insert("q".into(), 2);
        let small = Mono::var("q");
        assert!(big.dominates(&small));
        assert!(!small.dominates(&big));
        let mut a = Mono::one();
        a.pow2.coeffs.insert("n".into(), Q::int(-1));
        let mut b = a.clone();
        b.pow2.constant = -1;
        assert!(a.dominates(&b));
        let adv = Mono::adv(AdvAtom { assumption: "DDH".into(), adversary: "B".into() });
        assert!(Mono::one().dominates(&adv));
        assert!(!adv.dominates(&Mono::one()));
    }
}
