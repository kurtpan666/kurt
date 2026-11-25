//! Reading a sequence of games out of a proof.
//!
//! A proof by game hopping names its games ("Game G_0", "Hybrid H_2") and
//! bounds the distance between consecutive ones
//! (`|Pr[G_0] - Pr[G_1]| ≤ Adv^prg_G(D)`). This module recovers the games,
//! one justification per hop and, when the theorem states a bound, the
//! claim, as a draft in the `.hop` language. A draft whose hops were all
//! found is checked at once, so the arithmetic of the proof is confronted
//! with the bound the theorem claims.
//!
//! Everything here is a reading aid: a hop that could not be read is left as
//! a `TODO`, and nothing is reported as checked unless the checker ran.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;
use serde::Serialize;

static GAME_NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:(?:Game|Hybrid|Experiment|Hyb)\s*(?P<a>[GH]?_?\d{1,2})\b|(?P<b>[GH])_?(?P<n>\d{1,2})\b)")
        .expect("valid regex")
});

static ADV: LazyLock<Regex> = LazyLock::new(|| {
    // Adv^prg_G(D_1), Adv_{G}^{prg}(D), Adv^{ind-cpa}(B), Adv[PRG](D)
    Regex::new(
        r"Adv(?:\[(?P<n0>[A-Za-z][A-Za-z0-9-]*)\]|(?:_\{?[^()\s^{}]*\}?)?\^\{?(?P<n1>[A-Za-z][A-Za-z0-9-]*)\}?(?:_\{?[^()\s^{}]*\}?)?)\s*\(\s*(?P<adv>[A-Za-z][\w']*)\s*(?:,[^()]*)?\)",
    )
    .expect("valid regex")
});

static CLAIMED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"Adv[^≤<=.;]{0,60}?(?:≤|<=)\s*(?P<b>[^.;]+)").expect("valid regex"));

static HALF: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"Pr\[\s*(?P<g>[GH]_?\d{1,2})[^\]]*\]\s*=\s*1\s*/\s*2").expect("valid regex"));

static ADV_TERM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"Adv\[[^\]]*\](?:\([^)]*\))?").expect("valid regex"));

static IDENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Za-zα-ωλ][A-Za-z0-9_']*").expect("valid regex"));

#[derive(Clone, Debug, Serialize)]
pub struct SketchCheck {
    /// The bound the hops add up to.
    pub derived: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub claim: Option<String>,
    /// The claimed bound dominates the derived one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub claim_holds: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub residual: Option<String>,
    pub negligible: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct GameSketch {
    pub element: String,
    pub games: Vec<String>,
    /// Sentences of the proof that state a bound.
    pub hints: Vec<String>,
    /// A draft in the `.hop` language.
    pub draft: String,
    /// Hops whose justification was read from the proof.
    pub hops_read: usize,
    pub hops: usize,
    /// Present when every hop was read and the draft checks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check: Option<SketchCheck>,
}

/// The games named in a text, in order of first mention: `G0`, `G1`, `H2`.
pub fn game_names(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for c in GAME_NAME.captures_iter(text) {
        let name = if let Some(a) = c.name("a") {
            let a = a.as_str().replace('_', "");
            if a.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                let word = c.get(0).map(|m| m.as_str()).unwrap_or("");
                let prefix = if word.starts_with('H') { "H" } else { "G" };
                format!("{prefix}{a}")
            } else {
                a
            }
        } else {
            format!("{}{}", &c["b"], &c["n"])
        };
        if !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

/// A pattern matching every way `name` (e.g. `G1`) is written.
fn game_pattern(name: &str) -> String {
    let (letter, digits) = name.split_at(1);
    format!(r"(?:{letter}_?\{{?{digits}\}}?|(?:Game|Hybrid|Experiment|Hyb)\s*{digits})")
}

fn sentences(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let b = text.as_bytes();
    for i in 0..b.len() {
        let boundary = (b[i] == b'.' || b[i] == b';')
            && b.get(i + 1).is_none_or(|c| c.is_ascii_whitespace())
            // "e.g. " and "i.e. " are not sentence ends.
            && !(i >= 3 && matches!(&text[i.saturating_sub(3)..i], "e.g" | "i.e" | "cf" | " vs" | "Eq" | "Fig"));
        if boundary {
            let s = text[start..=i].trim();
            if !s.is_empty() {
                out.push(s);
            }
            start = i + 1;
        }
    }
    let rest = text[start.min(text.len())..].trim();
    if !rest.is_empty() {
        out.push(rest);
    }
    out
}

/// Converts a bound as written in a paper into the expression syntax of the
/// `.hop` language; `None` when it cannot be expressed.
pub fn to_expr(bound: &str) -> Option<String> {
    let mut s = bound.trim().trim_end_matches(['.', ',', ';']).trim().to_string();
    if s.is_empty() || s.contains("negl") || s.contains("…") || s.contains('ε') || s.contains("poly") {
        return None;
    }
    s = ADV
        .replace_all(&s, |c: &regex::Captures<'_>| {
            let name = c.name("n0").or_else(|| c.name("n1")).map(|m| m.as_str()).unwrap_or("X");
            let adv: String = c["adv"].chars().filter(|ch| ch.is_alphanumeric()).collect();
            format!("Adv[{}]({adv})", name.to_ascii_uppercase())
        })
        .into_owned();
    // What is left of an `Adv` could not be read.
    if s.replace("Adv[", "").contains("Adv") {
        return None;
    }
    let s = s
        .replace(['{', '('], "(")
        .replace(['}', ')'], ")")
        .replace(['·', '×', '⋅'], "*")
        .replace(['−', '–'], "-")
        .replace('λ', "lambda")
        .replace('ℓ', "l");
    // Juxtaposition is not multiplication in the checker's grammar.
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    kurt_games::expr::parse(&s).ok().map(|_| s)
}

/// Variables of an expression: those under a power of two are bit lengths,
/// the others polynomial quantities.
fn variables(exprs: &[String]) -> (BTreeSet<String>, BTreeSet<String>) {
    static POW2: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"2\s*\^\s*(?:\(([^()]*)\)|(-?\s*[A-Za-z][A-Za-z0-9_]*))").expect("valid regex"));
    let mut bits = BTreeSet::new();
    let mut poly = BTreeSet::new();
    for e in exprs {
        // Adversary and assumption names are not variables.
        let plain = ADV_TERM.replace_all(e, " ");
        for c in POW2.captures_iter(&plain) {
            let inner = c.get(1).or_else(|| c.get(2)).map(|m| m.as_str()).unwrap_or("");
            for m in IDENT.find_iter(inner) {
                bits.insert(m.as_str().to_string());
            }
        }
        for m in IDENT.find_iter(&plain) {
            let v = m.as_str();
            if !bits.contains(v) && v != "Pr" {
                poly.insert(v.to_string());
            }
        }
    }
    (bits, poly)
}

fn quote(s: &str, max: usize) -> String {
    let clean: String = s.replace('"', "'").split_whitespace().collect::<Vec<_>>().join(" ");
    if clean.chars().count() <= max {
        clean
    } else {
        let cut: String = clean.chars().take(max).collect();
        format!("{}…", cut.trim_end())
    }
}

const IDENTICAL_CUES: [&str; 12] = [
    "identical",
    "identically distributed",
    "distributed exactly",
    "same distribution",
    "perfectly indistinguishable",
    "does not change",
    "purely syntactic",
    "syntactic change",
    "conceptual change",
    "equivalent to",
    "is the same as",
    "bijection",
];

/// Reads the game sequence of a proof. `name` is the proof's name in the
/// draft, `heading` its title, `statement` the theorem being proven.
pub fn sketch(
    element: &str,
    name: &str,
    heading: &str,
    place: &str,
    statement: &str,
    proof: &str,
) -> Option<GameSketch> {
    let games = game_names(proof);
    if games.len() < 2 {
        return None;
    }
    let sents = sentences(proof);
    let hints: Vec<String> = sents
        .iter()
        .filter(|s| s.contains("Adv") || s.contains('≤') || s.contains("<=") || s.to_lowercase().contains("negligible"))
        .map(|s| s.to_string())
        .take(8)
        .collect();

    // What each game is, from the sentence that introduces it.
    let describe = |g: &str| -> String {
        let pat = game_pattern(g);
        let intro =
            Regex::new(&format!(r"(?:^|\b)(?:In\s+)?(?:Game\s+|Hybrid\s+)?{pat}\s*(?:is|,|:)?\s*(?P<d>.*)$")).ok();
        for s in &sents {
            if let Some(re) = &intro
                && let Some(c) = re.captures(s)
            {
                let d = c["d"].trim().trim_end_matches(['.', ';']);
                // "hybrids H_0, H_1, H_2 in which ...": a list, not a description.
                let listed = d.starts_with(',') || GAME_NAME.find(d).is_some_and(|m| m.start() == 0);
                if d.len() > 3 && !listed {
                    return quote(d, 110);
                }
            }
        }
        String::new()
    };

    let mut hop_lines: Vec<String> = Vec::new();
    let mut exprs: Vec<String> = Vec::new();
    let mut assumptions: BTreeSet<String> = BTreeSet::new();
    let mut read = 0usize;
    for w in games.windows(2) {
        let (a, b) = (&w[0], &w[1]);
        let (pa, pb) = (game_pattern(a), game_pattern(b));
        let distance = Regex::new(&format!(
            r"\|\s*Pr\[\s*{pa}[^\]]*\]\s*[-−–]\s*Pr\[\s*{pb}[^\]]*\]\s*\|\s*(?:≤|<=)\s*(?P<b>[^;]+?)(?:\.\s|\.$|;|$)"
        ))
        .ok();
        let bound = distance.as_ref().and_then(|re| re.captures(proof)).map(|c| c["b"].trim().to_string());
        let line = match bound.as_deref().map(|raw| (raw, to_expr(raw))) {
            Some((raw, Some(e))) => {
                read += 1;
                // A single advantage term is a reduction.
                let single = ADV.captures(raw).filter(|c| {
                    let whole = c.get(0).map(|m| m.as_str().trim()).unwrap_or("");
                    whole == raw.trim().trim_end_matches('.')
                });
                match single {
                    Some(c) => {
                        let assumption = c
                            .name("n0")
                            .or_else(|| c.name("n1"))
                            .map(|m| m.as_str().to_ascii_uppercase())
                            .unwrap_or_default();
                        let adv: String = c["adv"].chars().filter(|ch| ch.is_alphanumeric()).collect();
                        assumptions.insert(assumption.clone());
                        format!("  hop {a} -> {b} : reduction {assumption} by {adv}")
                    }
                    None => {
                        for c in ADV.captures_iter(raw) {
                            if let Some(n) = c.name("n0").or_else(|| c.name("n1")) {
                                assumptions.insert(n.as_str().to_ascii_uppercase());
                            }
                        }
                        exprs.push(e.clone());
                        format!("  hop {a} -> {b} : bound {e}")
                    }
                }
            }
            Some((raw, None)) => {
                format!("  hop {a} -> {b} : identical \"TODO: the proof bounds this hop by {}\"", quote(raw, 70))
            }
            None => {
                // No inequality: look for a sentence saying the games agree.
                let mention = Regex::new(&format!(r"\b{pb}\b")).ok();
                let cue = sents.iter().find(|s| {
                    mention.as_ref().is_some_and(|m| m.is_match(s)) && {
                        let l = s.to_lowercase();
                        IDENTICAL_CUES.iter().any(|c| l.contains(c))
                    }
                });
                match cue {
                    Some(s) => {
                        read += 1;
                        format!("  hop {a} -> {b} : identical \"{}\"", quote(s, 90))
                    }
                    None => format!("  hop {a} -> {b} : identical \"TODO: justify this hop\""),
                }
            }
        };
        hop_lines.push(line);
    }

    let first = &games[0];
    let last = &games[games.len() - 1];
    let guess = HALF.captures(proof).map(|c| c["g"].replace('_', "")).filter(|g| g == last);
    let claim = CLAIMED.captures(statement).and_then(|c| to_expr(&c["b"]));
    if let Some(c) = &claim {
        exprs.push(c.clone());
        for m in ADV.captures_iter(c) {
            if let Some(n) = m.name("n0") {
                assumptions.insert(n.as_str().to_string());
            }
        }
    }
    let (bits, poly) = variables(&exprs);

    let mut draft = format!(
        "# Read by Kurt from the proof of {heading}{place}.\n# Every hop is a lemma of its own; what is checked is that the bounds add up.\nproof {name} {{\n  title \"{}\"\n",
        heading.replace('"', "'")
    );
    if !assumptions.is_empty() {
        draft.push_str(&format!("  assume {}\n", assumptions.iter().cloned().collect::<Vec<_>>().join(", ")));
    }
    if !poly.is_empty() {
        draft.push_str(&format!("  poly {}\n", poly.iter().cloned().collect::<Vec<_>>().join(", ")));
    }
    if !bits.is_empty() {
        draft.push_str(&format!("  bits {}\n", bits.iter().cloned().collect::<Vec<_>>().join(", ")));
    }
    draft.push('\n');
    for g in &games {
        draft.push_str(&format!("  game {g} \"{}\"\n", describe(g)));
    }
    draft.push('\n');
    for l in &hop_lines {
        draft.push_str(l);
        draft.push('\n');
    }
    draft.push('\n');
    match &guess {
        Some(g) => {
            draft.push_str(&format!("  final {g} = 1/2\n"));
            draft.push_str(&format!("  advantage = |Pr[{first}] - 1/2|\n"));
        }
        None => draft.push_str(&format!("  advantage = |Pr[{first}] - Pr[{last}]|\n")),
    }
    if let Some(c) = &claim {
        draft.push_str(&format!("  claim {c}\n"));
    }
    draft.push_str("}\n");

    let hops = hop_lines.len();
    let check = if read == hops {
        kurt_games::check_source(&draft).ok().and_then(|r| r.into_iter().next()).map(|r| SketchCheck {
            derived: r.derived.clone(),
            claim: r.claim.as_ref().map(|c| c.claim.clone()),
            claim_holds: r.claim.as_ref().map(|c| c.holds),
            residual: r.claim.as_ref().and_then(|c| c.residual.clone()),
            negligible: r.negligibility == kurt_games::Negligibility::Negligible,
        })
    } else {
        None
    };
    // A draft must at least parse; otherwise fall back to the bare skeleton.
    let draft = if kurt_games::parse_proofs(&draft).is_ok() {
        draft
    } else {
        let mut d = format!("proof {name} {{\n  title \"{}\"\n", heading.replace('"', "'"));
        for g in &games {
            d.push_str(&format!("  game {g} \"\"\n"));
        }
        for w in games.windows(2) {
            d.push_str(&format!("  hop {} -> {} : identical \"TODO\"\n", w[0], w[1]));
        }
        d.push_str(&format!("  advantage = |Pr[{first}] - Pr[{last}]|\n}}\n"));
        d
    };
    Some(GameSketch { element: element.to_string(), games, hints, draft, hops_read: read, hops, check })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(game_names("Game 0 is real. In Game 1 we ... G2 and Hybrid H3"), vec!["G0", "G1", "G2", "H3"]);
        assert_eq!(game_names("hybrids H0, H1, H2"), vec!["H0", "H1", "H2"]);
        assert_eq!(game_names("Game G_0 and then G_1"), vec!["G0", "G1"]);
    }

    #[test]
    fn bounds_become_expressions() {
        assert_eq!(to_expr("Adv^prg_G(D_1)").as_deref(), Some("Adv[PRG](D1)"));
        assert_eq!(to_expr("Adv^{ind-cpa}_{Π}(B) + q^2/2^{n+1}.").as_deref(), Some("Adv[IND-CPA](B) + q^2/2^(n+1)"));
        assert_eq!(to_expr("2 · Adv_{G}^{prg}(D) + 2^{-λ}").as_deref(), Some("2 * Adv[PRG](D) + 2^(-lambda)"));
        assert_eq!(to_expr("negl(λ)"), None);
        assert_eq!(to_expr("Adv(A)"), None);
    }

    #[test]
    fn reads_a_proof_and_checks_it() {
        let statement = "Assuming PRGs exist, the scheme is hiding: for every A there are D_1, D_2 with Adv^hide(A) ≤ Adv^prg_G(D_1) + Adv^prg_G(D_2).";
        let proof = "We use a sequence of games. Game G_0 is a commitment to b = 0, that is c = G(s). In Game G_1 we replace G(s) by a uniform string u; by Lemma 2.4, |Pr[G_0] - Pr[G_1]| ≤ Adv^prg_G(D_1). In Game G_2 the sender sends c = u ⊕ r, which is distributed exactly as in G_1. Game G_3 is a commitment to b = 1, and |Pr[G_2] - Pr[G_3]| ≤ Adv^prg_G(D_2). The claim follows by the triangle inequality.";
        let s = sketch("theorem-3.2", "theorem_3_2", "Theorem 3.2", "", statement, proof).unwrap();
        assert_eq!(s.games, vec!["G0", "G1", "G2", "G3"]);
        assert_eq!((s.hops_read, s.hops), (3, 3));
        assert!(s.draft.contains("hop G0 -> G1 : reduction PRG by D1"), "{}", s.draft);
        assert!(s.draft.contains("hop G1 -> G2 : identical"), "{}", s.draft);
        assert!(s.draft.contains("game G0 \"a commitment to b = 0, that is c = G(s)\""), "{}", s.draft);
        assert!(s.draft.contains("claim Adv[PRG](D1) + Adv[PRG](D2)"), "{}", s.draft);
        let c = s.check.unwrap();
        assert_eq!(c.claim_holds, Some(true));
        assert!(c.negligible);
        assert_eq!(c.derived, "Adv[PRG](D1) + Adv[PRG](D2)");
        // A proof that loses a term does not match its claim.
        let wrong = statement.replace(" + Adv^prg_G(D_2)", "");
        let s = sketch("t", "t", "T", "", &wrong, proof).unwrap();
        assert_eq!(s.check.unwrap().claim_holds, Some(false));
    }

    #[test]
    fn unread_hops_stay_todo() {
        let s = sketch("t", "t", "T", "", "", "We define hybrids H_0, H_1, H_2 and conclude.").unwrap();
        assert_eq!((s.hops_read, s.hops), (0, 2));
        assert!(s.check.is_none());
        assert!(s.draft.contains("TODO"));
        assert!(kurt_games::parse_proofs(&s.draft).is_ok());
    }
}
