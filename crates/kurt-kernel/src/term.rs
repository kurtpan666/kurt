//! First-order terms.
//!
//! Every object Kurt reasons about (a primitive, a complexity class, an
//! assumption, a hypothetical claim extracted from a paper) is a term. Atoms
//! are terms whose head symbol names a predicate. The canonical textual form
//! produced by [`Term`]'s `Display` impl is what gets hashed into digests, so it
//! must be stable: no whitespace, `f(a,b)` application, `"..."` strings with
//! backslash escapes.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A substitution from variable names to terms. Ordered so that its
/// serialization (and thus every digest that covers it) is deterministic.
pub type Subst = BTreeMap<Arc<str>, Term>;

/// A first-order term.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Term {
    /// A logic variable; only allowed inside rules and queries.
    Var(Arc<str>),
    /// A constant symbol such as `owf` or `np`.
    Sym(Arc<str>),
    /// A string literal.
    Str(Arc<str>),
    /// A machine integer.
    Int(i64),
    /// An application `f(t1, ..., tn)` with `n >= 1`.
    App(Arc<str>, Arc<[Term]>),
}

impl Term {
    pub fn sym(name: &str) -> Term {
        Term::Sym(Arc::from(name))
    }

    pub fn var(name: &str) -> Term {
        Term::Var(Arc::from(name))
    }

    pub fn string(s: &str) -> Term {
        Term::Str(Arc::from(s))
    }

    /// Builds `f(args...)`, collapsing to a constant when `args` is empty.
    pub fn app(functor: &str, args: Vec<Term>) -> Term {
        if args.is_empty() { Term::sym(functor) } else { Term::App(Arc::from(functor), Arc::from(args)) }
    }

    /// Validated constructor for constants coming from untrusted input.
    pub fn try_sym(name: &str) -> Result<Term, TermError> {
        if is_symbol_name(name) { Ok(Term::sym(name)) } else { Err(TermError::BadSymbol(name.to_string())) }
    }

    /// The `(name, arity)` pair of an atom or constant, `None` otherwise.
    pub fn functor(&self) -> Option<(&str, usize)> {
        match self {
            Term::Sym(s) => Some((s, 0)),
            Term::App(f, args) => Some((f, args.len())),
            _ => None,
        }
    }

    pub fn args(&self) -> &[Term] {
        match self {
            Term::App(_, args) => args,
            _ => &[],
        }
    }

    pub fn is_ground(&self) -> bool {
        match self {
            Term::Var(_) => false,
            Term::App(_, args) => args.iter().all(Term::is_ground),
            _ => true,
        }
    }

    /// Nesting depth; constants have depth 1.
    pub fn depth(&self) -> usize {
        match self {
            Term::App(_, args) => 1 + args.iter().map(Term::depth).max().unwrap_or(0),
            _ => 1,
        }
    }

    /// Appends the variables of `self` to `out` in order of first occurrence.
    pub fn collect_vars(&self, out: &mut Vec<Arc<str>>) {
        match self {
            Term::Var(v) => {
                if !out.contains(v) {
                    out.push(v.clone());
                }
            }
            Term::App(_, args) => args.iter().for_each(|a| a.collect_vars(out)),
            _ => {}
        }
    }

    pub fn vars(&self) -> Vec<Arc<str>> {
        let mut out = Vec::new();
        self.collect_vars(&mut out);
        out
    }

    /// Applies a substitution. Unbound variables are left in place.
    pub fn apply(&self, subst: &Subst) -> Term {
        match self {
            Term::Var(v) => subst.get(v).cloned().unwrap_or_else(|| self.clone()),
            Term::App(f, args) => {
                if self.is_ground() {
                    return self.clone();
                }
                Term::App(f.clone(), args.iter().map(|a| a.apply(subst)).collect())
            }
            _ => self.clone(),
        }
    }

    /// One-way matching of a pattern against a ground term, extending
    /// `subst`. On failure `subst` may contain partial bindings; callers that
    /// need backtracking should clone before matching.
    pub fn match_ground(&self, ground: &Term, subst: &mut Subst) -> bool {
        match (self, ground) {
            (Term::Var(v), g) => match subst.get(v) {
                Some(bound) => bound == g,
                None => {
                    subst.insert(v.clone(), g.clone());
                    true
                }
            },
            (Term::App(f, args), Term::App(g, gargs)) => {
                f == g
                    && args.len() == gargs.len()
                    && args.iter().zip(gargs.iter()).all(|(a, b)| a.match_ground(b, subst))
            }
            (a, b) => a == b,
        }
    }

    /// Human-friendly rendering with spaces after commas.
    pub fn pretty(&self) -> String {
        let mut s = String::new();
        self.write(&mut s, ", ");
        s
    }

    fn write(&self, out: &mut String, sep: &str) {
        match self {
            Term::Var(v) | Term::Sym(v) => out.push_str(v),
            Term::Str(s) => write_quoted(out, s),
            Term::Int(i) => out.push_str(&i.to_string()),
            Term::App(f, args) => {
                out.push_str(f);
                out.push('(');
                for (i, a) in args.iter().enumerate() {
                    if i > 0 {
                        out.push_str(sep);
                    }
                    a.write(out, sep);
                }
                out.push(')');
            }
        }
    }

    /// Parses the canonical syntax (whitespace between tokens is tolerated).
    pub fn parse(src: &str) -> Result<Term, TermError> {
        let mut p = CanonParser { src: src.as_bytes(), pos: 0 };
        let t = p.term(0)?;
        p.skip_ws();
        if p.pos != p.src.len() {
            return Err(TermError::Syntax(p.pos, "trailing input".into()));
        }
        Ok(t)
    }
}

impl fmt::Display for Term {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut s = String::new();
        self.write(&mut s, ",");
        f.write_str(&s)
    }
}

impl fmt::Debug for Term {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl Serialize for Term {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for Term {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Term, D::Error> {
        let s = String::deserialize(d)?;
        Term::parse(&s).map_err(D::Error::custom)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TermError {
    #[error("not a valid symbol name: {0:?}")]
    BadSymbol(String),
    #[error("syntax error at byte {0}: {1}")]
    Syntax(usize, String),
}

/// `[a-z][A-Za-z0-9_]*`
pub fn is_symbol_name(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_lowercase()) && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// `[A-Z_][A-Za-z0-9_]*`
pub fn is_variable_name(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_uppercase() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn write_quoted(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
}

const MAX_PARSE_DEPTH: usize = 64;

struct CanonParser<'a> {
    src: &'a [u8],
    pos: usize,
}

impl CanonParser<'_> {
    fn skip_ws(&mut self) {
        while self.pos < self.src.len() && self.src[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn err<T>(&self, msg: &str) -> Result<T, TermError> {
        Err(TermError::Syntax(self.pos, msg.to_string()))
    }

    fn term(&mut self, depth: usize) -> Result<Term, TermError> {
        if depth > MAX_PARSE_DEPTH {
            return self.err("term nested too deeply");
        }
        self.skip_ws();
        let Some(&c) = self.src.get(self.pos) else {
            return self.err("unexpected end of input");
        };
        if c == b'"' {
            return self.string();
        }
        if c == b'-' || c.is_ascii_digit() {
            return self.int();
        }
        let start = self.pos;
        while self.pos < self.src.len() && (self.src[self.pos].is_ascii_alphanumeric() || self.src[self.pos] == b'_') {
            self.pos += 1;
        }
        let name = std::str::from_utf8(&self.src[start..self.pos]).unwrap_or_default();
        if name.is_empty() {
            return self.err("expected a term");
        }
        if is_variable_name(name) {
            return Ok(Term::var(name));
        }
        if !is_symbol_name(name) {
            return self.err("bad identifier");
        }
        self.skip_ws();
        if self.src.get(self.pos) != Some(&b'(') {
            return Ok(Term::sym(name));
        }
        self.pos += 1;
        let mut args = Vec::new();
        loop {
            args.push(self.term(depth + 1)?);
            self.skip_ws();
            match self.src.get(self.pos) {
                Some(b',') => self.pos += 1,
                Some(b')') => {
                    self.pos += 1;
                    break;
                }
                _ => return self.err("expected ',' or ')'"),
            }
        }
        Ok(Term::app(name, args))
    }

    fn string(&mut self) -> Result<Term, TermError> {
        self.pos += 1;
        let mut buf: Vec<u8> = Vec::new();
        loop {
            let Some(&c) = self.src.get(self.pos) else {
                return self.err("unterminated string");
            };
            self.pos += 1;
            match c {
                b'"' => break,
                b'\\' => {
                    let Some(&e) = self.src.get(self.pos) else {
                        return self.err("unterminated escape");
                    };
                    self.pos += 1;
                    buf.push(match e {
                        b'n' => b'\n',
                        b't' => b'\t',
                        b'"' => b'"',
                        b'\\' => b'\\',
                        _ => return self.err("unknown escape"),
                    });
                }
                c => buf.push(c),
            }
        }
        match String::from_utf8(buf) {
            Ok(s) => Ok(Term::string(&s)),
            Err(_) => self.err("invalid utf-8 in string"),
        }
    }

    fn int(&mut self) -> Result<Term, TermError> {
        let start = self.pos;
        if self.src[self.pos] == b'-' {
            self.pos += 1;
        }
        while self.pos < self.src.len() && self.src[self.pos].is_ascii_digit() {
            self.pos += 1;
        }
        let text = std::str::from_utf8(&self.src[start..self.pos]).unwrap_or_default();
        text.parse::<i64>().map(Term::Int).or_else(|_| self.err("bad integer"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_roundtrip() {
        let src = r#"suggest(caveat(rom), "line\n\"two\"", -12, X)"#;
        let t = Term::parse(src).unwrap();
        let canon = t.to_string();
        assert_eq!(canon, r#"suggest(caveat(rom),"line\n\"two\"",-12,X)"#);
        assert_eq!(Term::parse(&canon).unwrap(), t);
        assert_eq!(t.depth(), 3);
        assert!(!t.is_ground());
    }

    #[test]
    fn matching_and_substitution() {
        let pat = Term::parse("implies(A, B)").unwrap();
        let fact = Term::parse("implies(owf, prg)").unwrap();
        let mut s = Subst::new();
        assert!(pat.match_ground(&fact, &mut s));
        assert_eq!(pat.apply(&s), fact);
        let mut s2 = Subst::new();
        let same = Term::parse("implies(A, A)").unwrap();
        assert!(!same.match_ground(&fact, &mut s2));
    }

    #[test]
    fn rejects_garbage() {
        assert!(Term::parse("f(").is_err());
        assert!(Term::parse("f(a,)").is_err());
        assert!(Term::parse("Foo bar").is_err());
        assert!(Term::try_sym("Owf").is_err());
        assert!(Term::try_sym("p/poly").is_err());
    }
}
