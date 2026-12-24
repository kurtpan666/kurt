//! Expression syntax for bounds, e.g. `q^2 / 2^(n+1) + 2 * Adv[DDH](B)`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::Serialize;

use crate::poly::{AdvAtom, Lin, Mono, Poly, PolyError};
use crate::rational::Q;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "op", rename_all = "lowercase")]
pub enum Ast {
    Num { value: String },
    Var { name: String },
    Adv { assumption: String, adversary: Option<String> },
    Prob { game: String },
    Neg { arg: Box<Ast> },
    Abs { arg: Box<Ast> },
    Add { lhs: Box<Ast>, rhs: Box<Ast> },
    Sub { lhs: Box<Ast>, rhs: Box<Ast> },
    Mul { lhs: Box<Ast>, rhs: Box<Ast> },
    Div { lhs: Box<Ast>, rhs: Box<Ast> },
    Pow { base: Box<Ast>, exp: Box<Ast> },
}

impl fmt::Display for Ast {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Ast::Num { value } => write!(f, "{value}"),
            Ast::Var { name } => write!(f, "{name}"),
            Ast::Adv { assumption, adversary: Some(a) } => write!(f, "Adv[{assumption}]({a})"),
            Ast::Adv { assumption, adversary: None } => write!(f, "Adv[{assumption}]"),
            Ast::Prob { game } => write!(f, "Pr[{game}]"),
            Ast::Neg { arg } => write!(f, "-{arg}"),
            Ast::Abs { arg } => write!(f, "|{arg}|"),
            Ast::Add { lhs, rhs } => write!(f, "({lhs} + {rhs})"),
            Ast::Sub { lhs, rhs } => write!(f, "({lhs} - {rhs})"),
            Ast::Mul { lhs, rhs } => write!(f, "{lhs}·{rhs}"),
            Ast::Div { lhs, rhs } => write!(f, "{lhs}/{rhs}"),
            Ast::Pow { base, exp } => write!(f, "{base}^{exp}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ExprError {
    #[error("at column {0}: {1}")]
    Syntax(usize, String),
    #[error("{0}")]
    Semantic(String),
    #[error(transparent)]
    Poly(#[from] PolyError),
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(String),
    Ident(String),
    Sym(char),
}

fn lex(src: &str) -> Result<Vec<(usize, Tok)>, ExprError> {
    let mut out = Vec::new();
    let chars: Vec<(usize, char)> = src.char_indices().collect();
    let mut i = 0;
    while i < chars.len() {
        let (pos, c) = chars[i];
        if c.is_whitespace() {
            i += 1;
        } else if c.is_ascii_digit() || (c == '.' && chars.get(i + 1).is_some_and(|(_, d)| d.is_ascii_digit())) {
            let start = i;
            while i < chars.len() && (chars[i].1.is_ascii_digit() || chars[i].1 == '.') {
                i += 1;
            }
            out.push((pos, Tok::Num(chars[start..i].iter().map(|(_, c)| c).collect())));
        } else if c.is_alphabetic() || c == '_' || c == 'λ' {
            let start = i;
            while i < chars.len() && (chars[i].1.is_alphanumeric() || chars[i].1 == '_' || chars[i].1 == '\'') {
                i += 1;
            }
            out.push((pos, Tok::Ident(chars[start..i].iter().map(|(_, c)| c).collect())));
        } else if "+-*/^()[]|,·×−".contains(c) {
            let c = match c {
                '·' | '×' => '*',
                '−' => '-',
                c => c,
            };
            out.push((pos, Tok::Sym(c)));
            i += 1;
        } else {
            return Err(ExprError::Syntax(pos, format!("unexpected character {c:?}")));
        }
    }
    Ok(out)
}

struct Parser {
    toks: Vec<(usize, Tok)>,
    i: usize,
    end: usize,
    in_abs: bool,
    /// Parentheses, signs and exponents the parser is in.
    level: usize,
}

/// What is read at most: no bound of a proof comes near, and more would only
/// be a tree too deep to walk.
const MAX_TOKENS: usize = 2000;
const MAX_LEVEL: usize = 100;

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.i).map(|(_, t)| t)
    }

    fn pos(&self) -> usize {
        self.toks.get(self.i).map(|(p, _)| *p).unwrap_or(self.end)
    }

    fn eat(&mut self, c: char) -> bool {
        if self.peek() == Some(&Tok::Sym(c)) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, c: char) -> Result<(), ExprError> {
        if self.eat(c) { Ok(()) } else { Err(ExprError::Syntax(self.pos(), format!("expected `{c}`"))) }
    }

    fn expr(&mut self) -> Result<Ast, ExprError> {
        let mut lhs = self.term()?;
        loop {
            if self.eat('+') {
                let rhs = self.term()?;
                lhs = Ast::Add { lhs: Box::new(lhs), rhs: Box::new(rhs) };
            } else if self.eat('-') {
                let rhs = self.term()?;
                lhs = Ast::Sub { lhs: Box::new(lhs), rhs: Box::new(rhs) };
            } else {
                return Ok(lhs);
            }
        }
    }

    fn term(&mut self) -> Result<Ast, ExprError> {
        let mut lhs = self.unary()?;
        loop {
            if self.eat('*') {
                let rhs = self.unary()?;
                lhs = Ast::Mul { lhs: Box::new(lhs), rhs: Box::new(rhs) };
            } else if self.eat('/') {
                let rhs = self.unary()?;
                lhs = Ast::Div { lhs: Box::new(lhs), rhs: Box::new(rhs) };
            } else {
                return Ok(lhs);
            }
        }
    }

    /// Whatever nests passes through here.
    fn unary(&mut self) -> Result<Ast, ExprError> {
        if self.level == MAX_LEVEL {
            return Err(ExprError::Syntax(self.pos(), "nested too deeply".into()));
        }
        self.level += 1;
        let e = if self.eat('-') { self.unary().map(|e| Ast::Neg { arg: Box::new(e) }) } else { self.power() };
        self.level -= 1;
        e
    }

    fn power(&mut self) -> Result<Ast, ExprError> {
        let base = self.atom()?;
        if self.eat('^') {
            let exp = self.unary()?;
            return Ok(Ast::Pow { base: Box::new(base), exp: Box::new(exp) });
        }
        Ok(base)
    }

    fn atom(&mut self) -> Result<Ast, ExprError> {
        let pos = self.pos();
        match self.peek().cloned() {
            Some(Tok::Num(n)) => {
                self.i += 1;
                if Q::parse(&n).is_none() {
                    return Err(ExprError::Syntax(pos, format!("bad number `{n}`")));
                }
                Ok(Ast::Num { value: n })
            }
            Some(Tok::Ident(id)) => {
                self.i += 1;
                if (id == "Adv" || id == "Pr") && self.eat('[') {
                    let name = match self.peek().cloned() {
                        Some(Tok::Ident(x)) => {
                            self.i += 1;
                            x
                        }
                        _ => return Err(ExprError::Syntax(self.pos(), "expected a name".into())),
                    };
                    // Allow hyphenated names such as IND-CPA inside brackets.
                    let mut name = name;
                    while self.peek() == Some(&Tok::Sym('-')) {
                        self.i += 1;
                        match self.peek().cloned() {
                            Some(Tok::Ident(x)) => {
                                self.i += 1;
                                name.push('-');
                                name.push_str(&x);
                            }
                            Some(Tok::Num(x)) => {
                                self.i += 1;
                                name.push('-');
                                name.push_str(&x);
                            }
                            _ => return Err(ExprError::Syntax(self.pos(), "bad name".into())),
                        }
                    }
                    self.expect(']')?;
                    if id == "Pr" {
                        return Ok(Ast::Prob { game: name });
                    }
                    let adversary = if self.eat('(') {
                        let a = match self.peek().cloned() {
                            Some(Tok::Ident(x)) => {
                                self.i += 1;
                                x
                            }
                            _ => return Err(ExprError::Syntax(self.pos(), "expected an adversary name".into())),
                        };
                        self.expect(')')?;
                        Some(a)
                    } else {
                        None
                    };
                    return Ok(Ast::Adv { assumption: name, adversary });
                }
                Ok(Ast::Var { name: id })
            }
            Some(Tok::Sym('(')) => {
                self.i += 1;
                let e = self.expr()?;
                self.expect(')')?;
                Ok(e)
            }
            Some(Tok::Sym('|')) if !self.in_abs => {
                self.i += 1;
                self.in_abs = true;
                let e = self.expr()?;
                self.in_abs = false;
                self.expect('|')?;
                Ok(Ast::Abs { arg: Box::new(e) })
            }
            _ => Err(ExprError::Syntax(pos, "expected a number, a name or `(`".into())),
        }
    }
}

pub fn parse(src: &str) -> Result<Ast, ExprError> {
    let toks = lex(src)?;
    if let Some((pos, _)) = toks.get(MAX_TOKENS) {
        return Err(ExprError::Syntax(*pos, "too long".into()));
    }
    let mut p = Parser { toks, i: 0, end: src.len(), in_abs: false, level: 0 };
    let e = p.expr()?;
    if p.i != p.toks.len() {
        return Err(ExprError::Syntax(p.pos(), "unexpected trailing input".into()));
    }
    Ok(e)
}

/// The variables an expression may mention, and the adversary to use for
/// `Adv[X]` without an explicit adversary.
#[derive(Clone, Debug, Default)]
pub struct Scope {
    pub vars: BTreeSet<String>,
    pub default_adversary: String,
}

pub fn to_poly(ast: &Ast, scope: &Scope) -> Result<Poly, ExprError> {
    Ok(match ast {
        Ast::Num { value } => {
            Poly::constant(Q::parse(value).ok_or_else(|| ExprError::Semantic(format!("bad number {value}")))?)?
        }
        Ast::Var { name } => {
            if !scope.vars.contains(name) {
                return Err(ExprError::Semantic(format!(
                    "`{name}` is not declared (use `poly {name}` or `bits {name}`)"
                )));
            }
            Poly::mono(Mono::var(name))
        }
        Ast::Adv { assumption, adversary } => Poly::mono(Mono::adv(AdvAtom {
            assumption: assumption.clone(),
            adversary: adversary.clone().unwrap_or_else(|| scope.default_adversary.clone()),
        })),
        Ast::Prob { game } => {
            return Err(ExprError::Semantic(format!("Pr[{game}] may only appear in the advantage definition")));
        }
        Ast::Neg { arg } => to_poly(arg, scope)?.neg(),
        Ast::Abs { .. } => {
            return Err(ExprError::Semantic("absolute values may only appear in the advantage definition".into()));
        }
        Ast::Add { lhs, rhs } => to_poly(lhs, scope)?.add(&to_poly(rhs, scope)?)?,
        Ast::Sub { lhs, rhs } => to_poly(lhs, scope)?.sub(&to_poly(rhs, scope)?)?,
        Ast::Mul { lhs, rhs } => to_poly(lhs, scope)?.mul(&to_poly(rhs, scope)?)?,
        Ast::Div { lhs, rhs } => to_poly(lhs, scope)?.div(&to_poly(rhs, scope)?)?,
        Ast::Pow { base, exp } => {
            let e = to_poly(exp, scope)?;
            if let Some(k) = e.as_constant().filter(|k| k.is_integer()) {
                let k = i64::try_from(k.numer()).map_err(|_| ExprError::Semantic("exponent too large".into()))?;
                if k.abs() > 64 {
                    if matches!(**base, Ast::Num { ref value } if value == "2") {
                        let mut m = Mono::one();
                        m.pow2 = Lin::constant(k);
                        return Ok(Poly::mono(m));
                    }
                    return Err(ExprError::Semantic("exponent too large".into()));
                }
                return Ok(to_poly(base, scope)?.pow(k)?);
            }
            if !matches!(**base, Ast::Num { ref value } if value == "2") {
                return Err(ExprError::Semantic(format!(
                    "symbolic exponents are only supported for base 2, not `{base}`"
                )));
            }
            let lin = poly_to_lin(&e).ok_or_else(|| {
                ExprError::Semantic(format!("exponent `{exp}` must be linear in the declared variables"))
            })?;
            let mut m = Mono::one();
            m.pow2 = lin;
            Poly::mono(m)
        }
    })
}

/// Reads a polynomial as a linear form with integer constant, if possible.
pub fn poly_to_lin(p: &Poly) -> Option<Lin> {
    let mut lin = Lin::default();
    for (m, q) in &p.terms {
        if !m.advs.is_empty() || !m.pow2.coeffs.is_empty() {
            return None;
        }
        let k = m.pow2.constant;
        let scaled = if k >= 0 {
            q.mul(Q::int(1i128.checked_shl(k as u32)?)).ok()?
        } else {
            q.div(Q::int(1i128.checked_shl((-k) as u32)?)).ok()?
        };
        match m.vars.len() {
            0 => {
                if !scaled.is_integer() {
                    return None;
                }
                lin.constant = lin.constant.checked_add(i64::try_from(scaled.numer()).ok()?)?;
            }
            1 => {
                let (v, &e) = m.vars.iter().next()?;
                if e != 1 {
                    return None;
                }
                lin.coeffs.insert(v.clone(), scaled);
            }
            _ => return None,
        }
    }
    Some(lin)
}

/// Concrete values (as log2) of variables and advantage terms.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Assignment {
    /// variable → value
    pub vars: BTreeMap<String, f64>,
    /// assumption (or `assumption(adversary)`) → log2 of the advantage
    pub advs: BTreeMap<String, f64>,
}

/// Evaluates a numeric expression to log2 of its (positive) value.
pub fn eval_log2(ast: &Ast, a: &Assignment) -> Result<f64, ExprError> {
    let lse = |x: f64, y: f64| {
        let (hi, lo) = if x > y { (x, y) } else { (y, x) };
        if lo == f64::NEG_INFINITY { hi } else { hi + (1.0 + (lo - hi).exp2()).log2() }
    };
    Ok(match ast {
        Ast::Num { value } => {
            let q = Q::parse(value).ok_or_else(|| ExprError::Semantic(format!("bad number {value}")))?;
            if q.is_zero() {
                f64::NEG_INFINITY
            } else if q.is_negative() {
                return Err(ExprError::Semantic("negative concrete value".into()));
            } else {
                q.log2_abs()
            }
        }
        Ast::Var { name } => a
            .vars
            .get(name)
            .map(|v| v.log2())
            .ok_or_else(|| ExprError::Semantic(format!("no concrete value for `{name}`")))?,
        Ast::Adv { .. } | Ast::Prob { .. } | Ast::Abs { .. } => {
            return Err(ExprError::Semantic("unexpected term in a concrete value".into()));
        }
        Ast::Neg { .. } => return Err(ExprError::Semantic("negative concrete value".into())),
        Ast::Add { lhs, rhs } => lse(eval_log2(lhs, a)?, eval_log2(rhs, a)?),
        Ast::Sub { lhs, rhs } => {
            let (x, y) = (eval_log2(lhs, a)?, eval_log2(rhs, a)?);
            if y >= x {
                return Err(ExprError::Semantic("non-positive concrete value".into()));
            }
            x + (1.0 - (y - x).exp2()).log2()
        }
        Ast::Mul { lhs, rhs } => eval_log2(lhs, a)? + eval_log2(rhs, a)?,
        Ast::Div { lhs, rhs } => eval_log2(lhs, a)? - eval_log2(rhs, a)?,
        Ast::Pow { base, exp } => {
            let b = eval_log2(base, a)?;
            let e = eval_log2(exp, a);
            // Exponents may be negative, so evaluate them as plain numbers.
            let ev = match e {
                Ok(l) => l.exp2(),
                Err(_) => eval_signed(exp, a)?,
            };
            b * ev
        }
    })
}

/// Evaluates an expression that may be negative (exponents, prices in bits).
pub fn eval_signed(ast: &Ast, a: &Assignment) -> Result<f64, ExprError> {
    Ok(match ast {
        Ast::Num { value } => Q::parse(value).map(Q::to_f64).ok_or_else(|| ExprError::Semantic("bad number".into()))?,
        Ast::Var { name } => *a.vars.get(name).ok_or_else(|| ExprError::Semantic(format!("no value for `{name}`")))?,
        Ast::Neg { arg } => -eval_signed(arg, a)?,
        Ast::Add { lhs, rhs } => eval_signed(lhs, a)? + eval_signed(rhs, a)?,
        Ast::Sub { lhs, rhs } => eval_signed(lhs, a)? - eval_signed(rhs, a)?,
        Ast::Mul { lhs, rhs } => eval_signed(lhs, a)? * eval_signed(rhs, a)?,
        Ast::Div { lhs, rhs } => eval_signed(lhs, a)? / eval_signed(rhs, a)?,
        Ast::Pow { base, exp } => eval_signed(base, a)?.powf(eval_signed(exp, a)?),
        _ => return Err(ExprError::Semantic("unsupported term in exponent".into())),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scope(vars: &[&str]) -> Scope {
        Scope { vars: vars.iter().map(|s| s.to_string()).collect(), default_adversary: "A".into() }
    }

    #[test]
    fn what_no_proof_contains_is_refused() {
        for s in ["(".repeat(50_000), "-".repeat(50_000), "2^(".repeat(50_000), "1+".repeat(50_000)] {
            assert!(matches!(parse(&s), Err(ExprError::Syntax(..))));
        }
        assert!(parse(&format!("{}1{}", "(".repeat(60), ")".repeat(60))).is_ok());
        assert!(parse(&format!("1{}", "+1".repeat(900))).is_ok());
    }

    #[test]
    fn parses_and_normalizes() {
        let s = scope(&["q", "n"]);
        let p = to_poly(&parse("q*(q-1)/2^(n+1)").unwrap(), &s).unwrap();
        assert_eq!(p.to_string(), "q^2/2^(n+1) - q/2^(n+1)");
        let p = to_poly(&parse("2 * Adv[DDH](B) + 2^-128").unwrap(), &s).unwrap();
        assert_eq!(p.to_string(), "2·Adv[DDH](B) + 1/2^128");
        let p = to_poly(&parse("Adv[IND-CPA]").unwrap(), &s).unwrap();
        assert_eq!(p.to_string(), "Adv[IND-CPA](A)");
        assert!(to_poly(&parse("x + 1").unwrap(), &s).is_err());
        assert!(to_poly(&parse("q^n").unwrap(), &s).is_err());
        assert!(parse("q +").is_err());
    }

    #[test]
    fn concrete_evaluation() {
        let mut a = Assignment::default();
        a.vars.insert("q".into(), 2f64.powi(40));
        let v = eval_log2(&parse("q^2 / 2^256").unwrap(), &a).unwrap();
        assert!((v - (80.0 - 256.0)).abs() < 1e-9);
        let v = eval_log2(&parse("2^-128").unwrap(), &a).unwrap();
        assert!((v + 128.0).abs() < 1e-9);
    }
}
