//! The `.hop` language: one statement per line inside `proof NAME { ... }`.
//!
//! ```text
//! proof elgamal_ind_cpa {
//!   title "ElGamal is IND-CPA secure under DDH"
//!   adversary A
//!   assume DDH
//!   game G0 "the IND-CPA experiment with a uniform bit b"
//!   game G1 "replace g^(xy) by g^z"
//!   game G2 "the challenge is independent of b"
//!   hop G0 -> G1 : reduction DDH by B
//!   hop G1 -> G2 : identical "g^z · m_b is uniform"
//!   final G2 = 1/2
//!   advantage = |Pr[G0] - 1/2|
//!   claim Adv[DDH](B)
//!   price DDH = 128
//!   target 128
//! }
//! ```
//!
//! `poly` declares counts and `bits` lengths; `work` declares counts that grow
//! with what the attacker computes, such as its hash queries. `price` says how
//! many bits a problem is taken to cost, `concrete` gives the other numbers.

use serde::Serialize;

use crate::expr::{Ast, parse};
use crate::margins::problem_key;

#[derive(Clone, Debug, Serialize)]
pub struct GameDecl {
    pub id: String,
    pub description: String,
    pub line: usize,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Justification {
    /// The two games are identical (or differ only syntactically).
    Identical,
    /// A reduction B to assumption X, optionally lost `times` over.
    Reduction { assumption: String, adversary: String, times: Option<Ast> },
    /// Identical until bad, with Pr[bad] at most the expression.
    Bad { bound: Ast },
    /// Statistical distance at most the expression.
    Statistical { bound: Ast },
    /// Any other argument, bounded by the expression.
    Bound { bound: Ast },
}

#[derive(Clone, Debug, Serialize)]
pub struct HopDecl {
    pub from: String,
    pub to: String,
    pub justification: Justification,
    pub comment: Option<String>,
    pub line: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Relation {
    Eq,
    Le,
}

#[derive(Clone, Debug, Serialize)]
pub struct FinalDecl {
    pub game: String,
    pub relation: Relation,
    pub value: Ast,
    pub line: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Advantage {
    /// factor · |Pr[game] - 1/2|
    Guess { game: String },
    /// factor · Pr[game]
    Search { game: String },
    /// factor · |Pr[a] - Pr[b]|
    Distance { a: String, b: String },
}

#[derive(Clone, Debug, Serialize)]
pub struct AdvantageDecl {
    pub advantage: Advantage,
    pub factor: String,
    pub line: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct Concrete {
    /// A variable name, `Adv[X]` or `Adv[X](B)`.
    pub target: String,
    pub value: Ast,
    pub line: usize,
}

/// What a problem is taken to cost, in bits: `price DDH = 128`.
#[derive(Clone, Debug, Serialize)]
pub struct Price {
    /// `X`, or `X(B)` for one reduction only.
    pub target: String,
    pub value: Ast,
    pub line: usize,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct ProofSpec {
    pub name: String,
    pub title: Option<String>,
    pub adversary: String,
    pub security: String,
    pub poly_vars: Vec<String>,
    /// Those of the `poly_vars` that grow with the attacker's work.
    pub work_vars: Vec<String>,
    pub bit_vars: Vec<String>,
    pub assumptions: Vec<String>,
    pub games: Vec<GameDecl>,
    pub hops: Vec<HopDecl>,
    pub finals: Vec<FinalDecl>,
    pub advantage: Option<AdvantageDecl>,
    pub claim: Option<(Ast, usize)>,
    pub concrete: Vec<Concrete>,
    pub prices: Vec<Price>,
    /// The level wanted, in bits.
    pub target: Option<(Ast, usize)>,
    pub line: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, thiserror::Error)]
#[error("line {line}: {message}")]
pub struct DslError {
    pub line: usize,
    pub message: String,
}

fn err(line: usize, message: impl Into<String>) -> DslError {
    DslError { line, message: message.into() }
}

fn strip_comment(line: &str) -> &str {
    // Comments start with # or // outside of quotes.
    let mut in_quote = false;
    let bytes = line.as_bytes();
    for i in 0..bytes.len() {
        match bytes[i] {
            b'"' => in_quote = !in_quote,
            b'#' if !in_quote => return &line[..i],
            b'/' if !in_quote && bytes.get(i + 1) == Some(&b'/') => return &line[..i],
            _ => {}
        }
    }
    line
}

/// Splits a trailing `"quoted comment"` off a statement.
fn split_quoted(s: &str) -> (String, Option<String>) {
    let t = s.trim_end();
    if t.ends_with('"')
        && let Some(start) = t[..t.len() - 1].rfind('"')
    {
        return (t[..start].trim().to_string(), Some(t[start + 1..t.len() - 1].to_string()));
    }
    (t.to_string(), None)
}

fn ident(s: &str, line: usize) -> Result<String, DslError> {
    let s = s.trim();
    if !s.is_empty()
        && s.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_')
        && s.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-' || c == '\'')
    {
        Ok(s.to_string())
    } else {
        Err(err(line, format!("`{s}` is not a valid name")))
    }
}

fn expr(s: &str, line: usize) -> Result<Ast, DslError> {
    parse(s.trim()).map_err(|e| err(line, format!("in `{}`: {e}", s.trim())))
}

fn list(s: &str, line: usize) -> Result<Vec<String>, DslError> {
    s.split(',').map(|x| ident(x, line)).collect()
}

/// Parses every `proof` block in a source file.
pub fn parse_proofs(src: &str) -> Result<Vec<ProofSpec>, DslError> {
    let mut out = Vec::new();
    let mut cur: Option<ProofSpec> = None;
    for (i, raw) in src.lines().enumerate() {
        let line = i + 1;
        let text = strip_comment(raw).trim();
        if text.is_empty() {
            continue;
        }
        if cur.is_none() {
            let Some(rest) = text.strip_prefix("proof") else {
                return Err(err(line, "expected `proof NAME {`"));
            };
            let rest = rest.trim();
            let Some(name) = rest.strip_suffix('{') else {
                return Err(err(line, "expected `{` at the end of the line"));
            };
            cur = Some(ProofSpec {
                name: ident(name, line)?,
                adversary: "A".into(),
                security: "lambda".into(),
                line,
                ..ProofSpec::default()
            });
            continue;
        }
        if text == "}" {
            if let Some(p) = cur.take() {
                out.push(p);
            }
            continue;
        }
        let p = cur.as_mut().ok_or_else(|| err(line, "statement outside a proof block"))?;
        let (kw, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
        let rest = rest.trim();
        match kw {
            "title" => {
                let (_, q) = split_quoted(rest);
                p.title = Some(q.unwrap_or_else(|| rest.to_string()));
            }
            "adversary" => p.adversary = ident(rest, line)?,
            "security" => p.security = ident(rest, line)?,
            "poly" => p.poly_vars.extend(list(rest, line)?),
            "work" => {
                let names = list(rest, line)?;
                p.poly_vars.extend(names.iter().filter(|n| !p.poly_vars.contains(n)).cloned().collect::<Vec<_>>());
                p.work_vars.extend(names);
            }
            "bits" => p.bit_vars.extend(list(rest, line)?),
            "assume" => p.assumptions.extend(list(rest, line)?),
            "game" => {
                let (head, quoted) = split_quoted(rest);
                let (id, desc) = match head.split_once(':') {
                    Some((a, b)) => (a.trim().to_string(), Some(b.trim().to_string())),
                    None => (head.trim().to_string(), None),
                };
                p.games.push(GameDecl {
                    id: ident(&id, line)?,
                    description: quoted.or(desc).unwrap_or_default(),
                    line,
                });
            }
            "hop" => {
                let (head, comment) = split_quoted(rest);
                let (edge, just) =
                    head.split_once(':').ok_or_else(|| err(line, "expected `hop G -> H : justification`"))?;
                let (from, to) = edge.split_once("->").ok_or_else(|| err(line, "expected `G -> H`"))?;
                p.hops.push(HopDecl {
                    from: ident(from, line)?,
                    to: ident(to, line)?,
                    justification: justification(just.trim(), line)?,
                    comment,
                    line,
                });
            }
            "final" => {
                let (game, relation, value) = if let Some((g, v)) = rest.split_once("<=") {
                    (g, Relation::Le, v)
                } else if let Some((g, v)) = rest.split_once('≤') {
                    (g, Relation::Le, v)
                } else if let Some((g, v)) = rest.split_once('=') {
                    (g, Relation::Eq, v)
                } else {
                    return Err(err(line, "expected `final G = value` or `final G <= value`"));
                };
                let game = game.trim().trim_start_matches("Pr[").trim_end_matches(']');
                p.finals.push(FinalDecl { game: ident(game, line)?, relation, value: expr(value, line)?, line });
            }
            "advantage" => {
                let def = rest.trim_start_matches('=').trim();
                p.advantage = Some(advantage(def, line)?);
            }
            "claim" => {
                p.claim = Some((expr(claim_body(rest), line)?, line));
            }
            "concrete" => {
                for item in split_top_level(rest) {
                    let (target, value) = item.split_once('=').ok_or_else(|| err(line, "expected `name = value`"))?;
                    p.concrete.push(Concrete { target: target.trim().to_string(), value: expr(value, line)?, line });
                }
            }
            "price" => {
                for item in split_top_level(rest) {
                    let (target, value) = item.split_once('=').ok_or_else(|| err(line, "expected `problem = bits`"))?;
                    let target = problem_key(target);
                    ident(target.split('(').next().unwrap_or(""), line)?;
                    p.prices.push(Price { target, value: expr(value, line)?, line });
                }
            }
            "target" => p.target = Some((expr(rest.trim_start_matches('='), line)?, line)),
            other => return Err(err(line, format!("unknown statement `{other}`"))),
        }
    }
    if let Some(p) = cur {
        return Err(err(p.line, format!("proof `{}` is not closed with `}}`", p.name)));
    }
    Ok(out)
}

/// Strips an optional `Adv <=` / `Adv(A) ≤` prefix from a claim.
fn claim_body(rest: &str) -> &str {
    let r = rest.trim();
    if let Some(after) = r.strip_prefix("Adv") {
        let after = after.trim_start();
        let after = if after.starts_with('(') {
            after.find(')').map(|i| &after[i + 1..]).unwrap_or(after).trim_start()
        } else {
            after
        };
        if let Some(b) = after.strip_prefix("<=").or_else(|| after.strip_prefix('≤')) {
            return b.trim();
        }
    }
    r
}

fn split_top_level(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut cur = String::new();
    for c in s.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                out.push(std::mem::take(&mut cur));
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    if !cur.trim().is_empty() {
        out.push(cur);
    }
    out
}

fn justification(s: &str, line: usize) -> Result<Justification, DslError> {
    let (kw, rest) = s.split_once(char::is_whitespace).unwrap_or((s, ""));
    let rest = rest.trim();
    Ok(match kw {
        "identical" | "perfect" | "syntactic" | "equivalent" => Justification::Identical,
        "reduction" => {
            // reduction X by B [times e]
            let (x, after) = rest.split_once(" by ").ok_or_else(|| err(line, "expected `reduction X by B`"))?;
            let (b, times) = match after.split_once(" times ") {
                Some((b, t)) => (b, Some(expr(t, line)?)),
                None => (after, None),
            };
            Justification::Reduction { assumption: ident(x, line)?, adversary: ident(b, line)?, times }
        }
        "hybrid" => {
            // hybrid k reduction X by B
            let (k, red) =
                rest.split_once("reduction").ok_or_else(|| err(line, "expected `hybrid k reduction X by B`"))?;
            match justification(&format!("reduction {}", red.trim()), line)? {
                Justification::Reduction { assumption, adversary, .. } => {
                    Justification::Reduction { assumption, adversary, times: Some(expr(k, line)?) }
                }
                _ => return Err(err(line, "bad hybrid statement")),
            }
        }
        "bad" => Justification::Bad { bound: expr(rest, line)? },
        "statistical" => Justification::Statistical { bound: expr(rest, line)? },
        "bound" => Justification::Bound { bound: expr(rest, line)? },
        other => {
            return Err(err(
                line,
                format!(
                    "unknown justification `{other}` (use identical, reduction, hybrid, bad, statistical or bound)"
                ),
            ));
        }
    })
}

fn advantage(def: &str, line: usize) -> Result<AdvantageDecl, DslError> {
    let ast = expr(def, line)?;
    let (factor, inner) = match &ast {
        Ast::Mul { lhs, rhs } if matches!(**lhs, Ast::Num { .. }) => (lhs.to_string(), (**rhs).clone()),
        _ => ("1".to_string(), ast.clone()),
    };
    let bad = || err(line, "advantage must be |Pr[G] - 1/2|, Pr[G] or |Pr[G] - Pr[H]| (optionally times a constant)");
    let advantage = match inner {
        Ast::Prob { game } => Advantage::Search { game },
        Ast::Abs { arg } => match *arg {
            Ast::Sub { lhs, rhs } => match (*lhs, *rhs) {
                (Ast::Prob { game }, Ast::Div { .. } | Ast::Num { .. }) => Advantage::Guess { game },
                (Ast::Prob { game: a }, Ast::Prob { game: b }) => Advantage::Distance { a, b },
                _ => return Err(bad()),
            },
            _ => return Err(bad()),
        },
        _ => return Err(bad()),
    };
    Ok(AdvantageDecl { advantage, factor, line })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_proof() {
        let src = r#"
        # comment
        proof demo {
          title "Demo"
          poly q
          bits n
          assume DDH, PRF
          game G0 "real"
          game G1: middle
          game G2 "ideal"   // trailing comment
          hop G0 -> G1 : reduction PRF by B1 times q "hybrid over q queries"
          hop G1 -> G2 : bad q^2 / 2^(n+1)
          final G2 = 1/2
          advantage = 2 * |Pr[G0] - 1/2|
          claim Adv <= 2*q*Adv[PRF](B1) + q^2/2^n
          concrete q = 2^30, n = 128, Adv[PRF] = 2^-100
        }
        "#;
        let ps = parse_proofs(src).unwrap();
        assert_eq!(ps.len(), 1);
        let p = &ps[0];
        assert_eq!(p.assumptions, vec!["DDH", "PRF"]);
        assert_eq!(p.games[1].description, "middle");
        assert_eq!(p.hops[0].comment.as_deref(), Some("hybrid over q queries"));
        assert!(matches!(p.hops[1].justification, Justification::Bad { .. }));
        let adv = p.advantage.as_ref().unwrap();
        assert_eq!(adv.factor, "2");
        assert_eq!(adv.advantage, Advantage::Guess { game: "G0".into() });
        assert_eq!(p.concrete.len(), 3);
    }

    #[test]
    fn reports_errors() {
        assert_eq!(parse_proofs("proof x {\n  frobnicate\n}").unwrap_err().line, 2);
        assert!(parse_proofs("proof x {\n hop G0 G1 : identical\n}").is_err());
        assert!(parse_proofs("proof x {\n game G0").is_err());
    }
}
