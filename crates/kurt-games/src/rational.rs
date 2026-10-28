//! Exact rationals over i128 with overflow detection.

use std::cmp::Ordering;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("arithmetic overflow in exact rational computation")]
pub struct Overflow;

/// A rational number n/d in lowest terms with d > 0.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Q {
    n: i128,
    d: i128,
}

fn gcd(mut a: i128, mut b: i128) -> i128 {
    a = a.abs();
    b = b.abs();
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

// Arithmetic is checked and returns `Result`, so these methods cannot be the
// `std::ops` trait implementations their names suggest.
#[allow(clippy::should_implement_trait)]
impl Q {
    pub const ZERO: Q = Q { n: 0, d: 1 };
    pub const ONE: Q = Q { n: 1, d: 1 };

    pub fn new(n: i128, d: i128) -> Result<Q, Overflow> {
        if d == 0 {
            return Err(Overflow);
        }
        let g = gcd(n, d).max(1);
        let (mut n, mut d) = (n / g, d / g);
        if d < 0 {
            n = n.checked_neg().ok_or(Overflow)?;
            d = d.checked_neg().ok_or(Overflow)?;
        }
        Ok(Q { n, d })
    }

    pub fn int(n: i128) -> Q {
        Q { n, d: 1 }
    }

    pub fn numer(self) -> i128 {
        self.n
    }

    pub fn denom(self) -> i128 {
        self.d
    }

    pub fn is_zero(self) -> bool {
        self.n == 0
    }

    pub fn is_positive(self) -> bool {
        self.n > 0
    }

    pub fn is_negative(self) -> bool {
        self.n < 0
    }

    pub fn is_integer(self) -> bool {
        self.d == 1
    }

    pub fn neg(self) -> Q {
        Q { n: -self.n, d: self.d }
    }

    pub fn abs(self) -> Q {
        Q { n: self.n.abs(), d: self.d }
    }

    pub fn add(self, o: Q) -> Result<Q, Overflow> {
        let n = self
            .n
            .checked_mul(o.d)
            .and_then(|a| o.n.checked_mul(self.d).and_then(|b| a.checked_add(b)))
            .ok_or(Overflow)?;
        let d = self.d.checked_mul(o.d).ok_or(Overflow)?;
        Q::new(n, d)
    }

    pub fn sub(self, o: Q) -> Result<Q, Overflow> {
        self.add(o.neg())
    }

    pub fn mul(self, o: Q) -> Result<Q, Overflow> {
        // Cross-reduce first to keep numbers small.
        let g1 = gcd(self.n, o.d).max(1);
        let g2 = gcd(o.n, self.d).max(1);
        let n = (self.n / g1).checked_mul(o.n / g2).ok_or(Overflow)?;
        let d = (self.d / g2).checked_mul(o.d / g1).ok_or(Overflow)?;
        Q::new(n, d)
    }

    pub fn recip(self) -> Result<Q, Overflow> {
        Q::new(self.d, self.n)
    }

    pub fn div(self, o: Q) -> Result<Q, Overflow> {
        self.mul(o.recip()?)
    }

    /// Writes self = q · 2^k with q having odd numerator and denominator
    /// (or q = 0). Returns (q, k).
    pub fn split_pow2(self) -> (Q, i64) {
        if self.n == 0 {
            return (Q::ZERO, 0);
        }
        let tn = self.n.trailing_zeros() as i64;
        let td = self.d.trailing_zeros() as i64;
        (Q { n: self.n >> tn, d: self.d >> td }, tn - td)
    }

    pub fn to_f64(self) -> f64 {
        self.n as f64 / self.d as f64
    }

    pub fn log2_abs(self) -> f64 {
        (self.n.unsigned_abs() as f64).log2() - (self.d as f64).log2()
    }

    /// Parses `12`, `-3`, `0.25`, `3/4`.
    pub fn parse(s: &str) -> Option<Q> {
        let s = s.trim();
        if let Some((a, b)) = s.split_once('/') {
            return Q::new(a.trim().parse().ok()?, b.trim().parse().ok()?).ok();
        }
        if let Some((int, frac)) = s.split_once('.') {
            let digits = frac.len() as u32;
            if digits > 30 {
                return None;
            }
            let scale = 10i128.checked_pow(digits)?;
            let neg = int.starts_with('-');
            let ip: i128 = if int.is_empty() || int == "-" { 0 } else { int.parse().ok()? };
            let fp: i128 = if frac.is_empty() { 0 } else { frac.parse().ok()? };
            let n = ip.checked_mul(scale)?.checked_add(if neg { -fp } else { fp })?;
            return Q::new(n, scale).ok();
        }
        s.parse().ok().map(Q::int)
    }
}

impl PartialOrd for Q {
    fn partial_cmp(&self, other: &Q) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Q {
    fn cmp(&self, other: &Q) -> Ordering {
        // Compare n1/d1 with n2/d2 without overflow by falling back to f64
        // only when the exact products overflow.
        match (self.n.checked_mul(other.d), other.n.checked_mul(self.d)) {
            (Some(a), Some(b)) => a.cmp(&b),
            _ => self.to_f64().partial_cmp(&other.to_f64()).unwrap_or(Ordering::Equal),
        }
    }
}

impl fmt::Display for Q {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.d == 1 { write!(f, "{}", self.n) } else { write!(f, "{}/{}", self.n, self.d) }
    }
}

impl fmt::Debug for Q {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arithmetic() {
        let a = Q::new(1, 3).unwrap();
        let b = Q::new(1, 6).unwrap();
        assert_eq!(a.add(b).unwrap(), Q::new(1, 2).unwrap());
        assert_eq!(a.mul(b).unwrap(), Q::new(1, 18).unwrap());
        assert_eq!(a.sub(a).unwrap(), Q::ZERO);
        assert!(a > b);
        assert_eq!(Q::parse("0.25").unwrap(), Q::new(1, 4).unwrap());
        assert_eq!(Q::parse("-1.5").unwrap(), Q::new(-3, 2).unwrap());
        assert_eq!(Q::parse("3/12").unwrap(), Q::new(1, 4).unwrap());
        assert_eq!(Q::new(12, 40).unwrap().split_pow2(), (Q::new(3, 5).unwrap(), -1));
        assert!(Q::int(i128::MAX).add(Q::ONE).is_err());
    }
}
