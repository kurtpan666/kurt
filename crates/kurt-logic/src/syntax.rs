//! Concrete syntax of Kurt Logic (`.kl` files).
//!
//! ```text
//! % Facts are ground atoms. Annotations attach provenance.
//! @cite("HILL99") @status(theorem)
//! implies_bb(owf, prg).
//!
//! % Rules are Horn clauses and must carry an id.
//! @id(bb_trans) @note("Black-box constructions compose.")
//! implies_bb(A, C) :- implies_bb(A, B), implies_bb(B, C), neq(A, C).
//! ```
//!
//! Comments start with `%` or `//` and run to the end of the line; `/* */`
//! block comments are also accepted. Queries use `?- atom, atom.`

use std::fmt;

use kurt_kernel::{Fact, Meta, Rule, Status, Term, Theory, TheoryError};
use serde::Serialize;

/// A source position, 1-based.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Pos {
    pub line: u32,
    pub col: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Diagnostic {
    pub file: String,
    pub pos: Pos,
    pub message: String,
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}:{}: {}", self.file, self.pos.line, self.pos.col, self.message)
    }
}

impl std::error::Error for Diagnostic {}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Ident(String),
    Var(String),
    Str(String),
    Int(i64),
    LParen,
    RParen,
    Comma,
    Dot,
    Neck,
    Query,
    At,
    Eof,
}

impl fmt::Display for Tok {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Tok::Ident(s) | Tok::Var(s) => write!(f, "`{s}`"),
            Tok::Str(_) => f.write_str("a string"),
            Tok::Int(i) => write!(f, "`{i}`"),
            Tok::LParen => f.write_str("`(`"),
            Tok::RParen => f.write_str("`)`"),
            Tok::Comma => f.write_str("`,`"),
            Tok::Dot => f.write_str("`.`"),
            Tok::Neck => f.write_str("`:-`"),
            Tok::Query => f.write_str("`?-`"),
            Tok::At => f.write_str("`@`"),
            Tok::Eof => f.write_str("end of input"),
        }
    }
}

struct Lexer<'a> {
    src: &'a str,
    bytes: &'a [u8],
    i: usize,
    line: u32,
    col: u32,
}

impl<'a> Lexer<'a> {
    fn new(src: &'a str) -> Self {
        Lexer { src, bytes: src.as_bytes(), i: 0, line: 1, col: 1 }
    }

    fn pos(&self) -> Pos {
        Pos { line: self.line, col: self.col }
    }

    fn bump(&mut self) -> Option<u8> {
        let c = *self.bytes.get(self.i)?;
        self.i += 1;
        if c == b'\n' {
            self.line += 1;
            self.col = 1;
        } else if c & 0xC0 != 0x80 {
            self.col += 1;
        }
        Some(c)
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.i).copied()
    }

    fn peek2(&self) -> Option<u8> {
        self.bytes.get(self.i + 1).copied()
    }

    fn skip_trivia(&mut self) -> Result<(), (Pos, String)> {
        loop {
            match (self.peek(), self.peek2()) {
                (Some(c), _) if c.is_ascii_whitespace() => {
                    self.bump();
                }
                (Some(b'%'), _) | (Some(b'/'), Some(b'/')) => {
                    while let Some(c) = self.peek() {
                        if c == b'\n' {
                            break;
                        }
                        self.bump();
                    }
                }
                (Some(b'/'), Some(b'*')) => {
                    let start = self.pos();
                    self.bump();
                    self.bump();
                    loop {
                        match (self.peek(), self.peek2()) {
                            (Some(b'*'), Some(b'/')) => {
                                self.bump();
                                self.bump();
                                break;
                            }
                            (Some(_), _) => {
                                self.bump();
                            }
                            (None, _) => return Err((start, "unterminated block comment".into())),
                        }
                    }
                }
                _ => return Ok(()),
            }
        }
    }

    fn next(&mut self) -> Result<(Pos, Tok), (Pos, String)> {
        self.skip_trivia()?;
        let pos = self.pos();
        let Some(c) = self.peek() else {
            return Ok((pos, Tok::Eof));
        };
        let tok = match c {
            b'(' => {
                self.bump();
                Tok::LParen
            }
            b')' => {
                self.bump();
                Tok::RParen
            }
            b',' => {
                self.bump();
                Tok::Comma
            }
            b'.' => {
                self.bump();
                Tok::Dot
            }
            b'@' => {
                self.bump();
                Tok::At
            }
            b':' if self.peek2() == Some(b'-') => {
                self.bump();
                self.bump();
                Tok::Neck
            }
            b'?' if self.peek2() == Some(b'-') => {
                self.bump();
                self.bump();
                Tok::Query
            }
            b'"' => self.string(pos)?,
            b'-' if self.peek2().is_some_and(|d| d.is_ascii_digit()) => self.int(pos)?,
            c if c.is_ascii_digit() => self.int(pos)?,
            c if c.is_ascii_alphabetic() || c == b'_' => {
                let start = self.i;
                while self.peek().is_some_and(|c| c.is_ascii_alphanumeric() || c == b'_') {
                    self.bump();
                }
                let word = self.src[start..self.i].to_string();
                if c.is_ascii_uppercase() || c == b'_' { Tok::Var(word) } else { Tok::Ident(word) }
            }
            _ => {
                let ch = self.src[self.i..].chars().next().unwrap_or('?');
                return Err((pos, format!("unexpected character {ch:?}")));
            }
        };
        Ok((pos, tok))
    }

    fn string(&mut self, pos: Pos) -> Result<Tok, (Pos, String)> {
        self.bump();
        let mut out = String::new();
        loop {
            let Some(c) = self.peek() else {
                return Err((pos, "unterminated string".into()));
            };
            if c == b'"' {
                self.bump();
                return Ok(Tok::Str(out));
            }
            if c == b'\\' {
                self.bump();
                let e = self.bump().ok_or((pos, "unterminated escape".to_string()))?;
                out.push(match e {
                    b'n' => '\n',
                    b't' => '\t',
                    b'"' => '"',
                    b'\\' => '\\',
                    _ => return Err((self.pos(), "unknown escape".into())),
                });
                continue;
            }
            // Copy one UTF-8 scalar.
            let ch = self.src[self.i..].chars().next().unwrap_or('\u{FFFD}');
            for _ in 0..ch.len_utf8() {
                self.bump();
            }
            out.push(ch);
        }
    }

    fn int(&mut self, pos: Pos) -> Result<Tok, (Pos, String)> {
        let start = self.i;
        if self.peek() == Some(b'-') {
            self.bump();
        }
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.bump();
        }
        self.src[start..self.i].parse().map(Tok::Int).map_err(|_| (pos, "integer out of range".into()))
    }
}

/// Provenance annotations collected in front of a clause.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Annotations {
    pub id: Option<String>,
    pub cite: Vec<String>,
    pub status: Option<Status>,
    pub note: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ClauseKind {
    Fact { atom: Term },
    Rule { head: Term, body: Vec<Term> },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Clause {
    pub kind: ClauseKind,
    pub ann: Annotations,
    pub pos: Pos,
}

struct Parser<'a> {
    lex: Lexer<'a>,
    file: String,
    tok: Tok,
    pos: Pos,
}

type PResult<T> = Result<T, Diagnostic>;

impl<'a> Parser<'a> {
    fn new(file: &str, src: &'a str) -> PResult<Self> {
        let mut p = Parser { lex: Lexer::new(src), file: file.to_string(), tok: Tok::Eof, pos: Pos::default() };
        p.advance()?;
        Ok(p)
    }

    fn diag(&self, pos: Pos, message: impl Into<String>) -> Diagnostic {
        Diagnostic { file: self.file.clone(), pos, message: message.into() }
    }

    fn advance(&mut self) -> PResult<()> {
        match self.lex.next() {
            Ok((pos, tok)) => {
                self.pos = pos;
                self.tok = tok;
                Ok(())
            }
            Err((pos, msg)) => Err(self.diag(pos, msg)),
        }
    }

    fn expect(&mut self, want: Tok) -> PResult<()> {
        if self.tok == want {
            self.advance()
        } else {
            Err(self.diag(self.pos, format!("expected {want}, found {}", self.tok)))
        }
    }

    fn term(&mut self, depth: usize) -> PResult<Term> {
        if depth > 32 {
            return Err(self.diag(self.pos, "term nested too deeply"));
        }
        let pos = self.pos;
        let tok = std::mem::replace(&mut self.tok, Tok::Eof);
        self.advance()?;
        match tok {
            Tok::Var(v) => Ok(Term::var(&v)),
            Tok::Str(s) => Ok(Term::string(&s)),
            Tok::Int(i) => Ok(Term::Int(i)),
            Tok::Ident(name) => {
                if self.tok != Tok::LParen {
                    return Ok(Term::sym(&name));
                }
                self.advance()?;
                let mut args = vec![self.term(depth + 1)?];
                while self.tok == Tok::Comma {
                    self.advance()?;
                    args.push(self.term(depth + 1)?);
                }
                self.expect(Tok::RParen)?;
                Ok(Term::app(&name, args))
            }
            other => Err(self.diag(pos, format!("expected a term, found {other}"))),
        }
    }

    fn atom(&mut self) -> PResult<Term> {
        let pos = self.pos;
        let t = self.term(0)?;
        match t {
            Term::Sym(_) | Term::App(..) => Ok(t),
            other => Err(self.diag(pos, format!("`{other}` is not an atom"))),
        }
    }

    fn annotation(&mut self, ann: &mut Annotations) -> PResult<()> {
        let pos = self.pos;
        self.expect(Tok::At)?;
        let Tok::Ident(name) = self.tok.clone() else {
            return Err(self.diag(self.pos, "expected an annotation name after `@`"));
        };
        self.advance()?;
        self.expect(Tok::LParen)?;
        let mut args = Vec::new();
        loop {
            let tok = std::mem::replace(&mut self.tok, Tok::Eof);
            let apos = self.pos;
            self.advance()?;
            match tok {
                Tok::Str(s) | Tok::Ident(s) | Tok::Var(s) => args.push(s),
                Tok::Int(i) => args.push(i.to_string()),
                other => {
                    return Err(self.diag(apos, format!("bad annotation argument {other}")));
                }
            }
            if self.tok == Tok::Comma {
                self.advance()?;
            } else {
                break;
            }
        }
        self.expect(Tok::RParen)?;
        let one = |args: &[String]| -> PResult<String> {
            match args {
                [a] => Ok(a.clone()),
                _ => Err(self.diag(pos, format!("@{name} takes exactly one argument"))),
            }
        };
        match name.as_str() {
            "id" => ann.id = Some(one(&args)?),
            "cite" => ann.cite.extend(args),
            "note" => ann.note = Some(one(&args)?),
            "status" => {
                let s = one(&args)?;
                ann.status = Some(match s.as_str() {
                    "theorem" => Status::Theorem,
                    "folklore" => Status::Folklore,
                    "conjecture" => Status::Conjecture,
                    "assumption" => Status::Assumption,
                    "definition" => Status::Definition,
                    "heuristic" => Status::Heuristic,
                    "barrier" => Status::Barrier,
                    _ => return Err(self.diag(pos, format!("unknown status `{s}`"))),
                });
            }
            _ => return Err(self.diag(pos, format!("unknown annotation `@{name}`"))),
        }
        Ok(())
    }

    fn clause(&mut self) -> PResult<Clause> {
        let mut ann = Annotations::default();
        while self.tok == Tok::At {
            self.annotation(&mut ann)?;
        }
        let pos = self.pos;
        let head = self.atom()?;
        let kind = if self.tok == Tok::Neck {
            self.advance()?;
            let mut body = vec![self.atom()?];
            while self.tok == Tok::Comma {
                self.advance()?;
                body.push(self.atom()?);
            }
            ClauseKind::Rule { head, body }
        } else {
            ClauseKind::Fact { atom: head }
        };
        if self.tok != Tok::Dot {
            return Err(self.diag(self.pos, format!("expected `.` or `:-` after the clause, found {}", self.tok)));
        }
        self.advance()?;
        Ok(Clause { kind, ann, pos })
    }
}

/// Parses a whole `.kl` file.
pub fn parse_file(file: &str, src: &str) -> Result<Vec<Clause>, Diagnostic> {
    let mut p = Parser::new(file, src)?;
    let mut out = Vec::new();
    while p.tok != Tok::Eof {
        out.push(p.clause()?);
    }
    Ok(out)
}

/// Parses a conjunctive query: `?- a(X), b(X).` (the `?-` and the final `.`
/// are optional).
pub fn parse_query(src: &str) -> Result<Vec<Term>, Diagnostic> {
    let mut p = Parser::new("<query>", src)?;
    if p.tok == Tok::Query {
        p.advance()?;
    }
    let mut goals = vec![p.atom()?];
    while p.tok == Tok::Comma {
        p.advance()?;
        goals.push(p.atom()?);
    }
    if p.tok == Tok::Dot {
        p.advance()?;
    }
    if p.tok != Tok::Eof {
        return Err(p.diag(p.pos, format!("unexpected {} after query", p.tok)));
    }
    Ok(goals)
}

/// A parsed program: the clauses of several files, in order.
#[derive(Clone, Debug, Default)]
pub struct Program {
    pub clauses: Vec<(String, Clause)>,
}

impl Program {
    pub fn add_file(&mut self, file: &str, src: &str) -> Result<(), Diagnostic> {
        for c in parse_file(file, src)? {
            self.clauses.push((file.to_string(), c));
        }
        Ok(())
    }

    /// Validates the program and turns it into a kernel theory. Facts without
    /// an explicit `@id` are named by their canonical text; rules must be
    /// named explicitly so that certificates stay meaningful across edits.
    pub fn into_theory(self) -> Result<Theory, Diagnostic> {
        let mut facts = Vec::new();
        let mut rules = Vec::new();
        let mut where_is = std::collections::HashMap::new();
        for (file, c) in self.clauses {
            let source = format!("{file}:{}", c.pos.line);
            let meta = Meta {
                cite: c.ann.cite.clone(),
                status: c.ann.status.unwrap_or(Status::Theorem),
                note: c.ann.note.clone(),
                source: Some(source),
            };
            match c.kind {
                ClauseKind::Fact { atom } => {
                    let id = c.ann.id.clone().unwrap_or_else(|| atom.to_string());
                    where_is.insert(id.clone(), (file.clone(), c.pos));
                    facts.push(Fact { id, atom, meta });
                }
                ClauseKind::Rule { head, body } => {
                    let Some(id) = c.ann.id.clone() else {
                        return Err(Diagnostic {
                            file,
                            pos: c.pos,
                            message: format!("rule `{}` needs an @id(...) annotation", head.pretty()),
                        });
                    };
                    where_is.insert(id.clone(), (file.clone(), c.pos));
                    rules.push(Rule { id, head, body, meta });
                }
            }
        }
        Theory::new(facts, rules).map_err(|e| {
            let id = match &e {
                TheoryError::DuplicateId(id)
                | TheoryError::NonGroundFact(id)
                | TheoryError::NotAnAtom(id, _)
                | TheoryError::BuiltinRedefined(id, _)
                | TheoryError::EmptyBody(id)
                | TheoryError::UnsafeHead(id, _)
                | TheoryError::UnboundBuiltin(id, _, _)
                | TheoryError::BuiltinArity(id, _) => id.clone(),
                TheoryError::ArityMismatch(_, _, _, _, second) => second.clone(),
            };
            let (file, pos) = where_is.get(&id).cloned().unwrap_or_else(|| ("<theory>".to_string(), Pos::default()));
            Diagnostic { file, pos, message: e.to_string() }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = r#"
        % Minicrypt in two lines.
        @cite("HILL99") @status(theorem)
        implies(owf, prg).
        @cite("GGM86", "Gol01") @note("tree construction")
        implies(prg, prf).   // trailing comment
        /* block
           comment */
        @id(trans)
        implies(A, C) :- implies(A, B), implies(B, C), neq(A, C).
        holds(x).
        label(x, "Gödel \"K\"", -3).
    "#;

    #[test]
    fn parses_clauses_and_annotations() {
        let clauses = parse_file("t.kl", SRC).unwrap();
        assert_eq!(clauses.len(), 5);
        assert_eq!(clauses[0].ann.cite, vec!["HILL99"]);
        assert_eq!(clauses[1].ann.cite, vec!["GGM86", "Gol01"]);
        assert_eq!(clauses[1].ann.note.as_deref(), Some("tree construction"));
        assert!(matches!(clauses[2].kind, ClauseKind::Rule { ref body, .. } if body.len() == 3));
        assert_eq!(clauses[2].pos.line, 10);
        match &clauses[4].kind {
            ClauseKind::Fact { atom } => {
                assert_eq!(atom.to_string(), r#"label(x,"Gödel \"K\"",-3)"#)
            }
            _ => panic!(),
        }
        let mut prog = Program::default();
        prog.add_file("t.kl", SRC).unwrap();
        let th = prog.into_theory().unwrap();
        assert!(th.fact("implies(owf,prg)").is_some());
        assert!(th.rule("trans").is_some());
        assert_eq!(th.fact("implies(owf,prg)").unwrap().meta.source.as_deref(), Some("t.kl:4"));
    }

    #[test]
    fn reports_errors_with_positions() {
        let err = parse_file("e.kl", "p(a).\nq(b) r.").unwrap_err();
        assert_eq!(err.pos.line, 2);
        let err = parse_file("e.kl", "@cite(\"x\") @bogus(1) p(a).").unwrap_err();
        assert!(err.message.contains("unknown annotation"));
        let mut prog = Program::default();
        prog.add_file("e.kl", "p(a).\nq(X) :- p(X).").unwrap();
        let err = prog.into_theory().unwrap_err();
        assert!(err.message.contains("needs an @id"));
        let mut prog = Program::default();
        prog.add_file("e.kl", "p(a).\n@id(r) q(X, Y) :- p(X).").unwrap();
        let err = prog.into_theory().unwrap_err();
        assert_eq!(err.pos.line, 2);
        assert!(err.message.contains("unsafe"));
    }

    #[test]
    fn parses_queries() {
        let q = parse_query("?- implies(owf, X), implies(X, prf).").unwrap();
        assert_eq!(q.len(), 2);
        assert_eq!(parse_query("holds(owf)").unwrap().len(), 1);
        assert!(parse_query("holds(owf) extra").is_err());
    }
}
