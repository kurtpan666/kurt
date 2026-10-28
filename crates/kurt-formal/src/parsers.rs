//! Reading verdicts out of tool output.
//!
//! Parsers are deliberately lenient: they look for the stable result lines
//! each tool prints and fall back to the exit code. Every result keeps the
//! raw output so nothing is hidden from the user.

use std::sync::LazyLock;

use regex::Regex;
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ParserKind {
    ProVerif,
    Tamarin,
    CryptoVerif,
    EasyCrypt,
    Coq,
    Lean,
    Isabelle,
    FStar,
    Smt,
    Verifpal,
    DeepSec,
    Squirrel,
    Verus,
    ExitCode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// Every property was established.
    Verified,
    /// A property was refuted (attack trace, counterexample, `sat`).
    Falsified,
    /// The tool could not decide some property.
    Inconclusive,
    /// The input was rejected (syntax or type errors, failed proof scripts).
    Failed,
    /// The tool could not be run or timed out.
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemStatus {
    Verified,
    Falsified,
    Unknown,
    Error,
    Warning,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Item {
    pub name: String,
    pub status: ItemStatus,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
}

fn item(name: impl Into<String>, status: ItemStatus, detail: impl Into<String>, line: Option<u32>) -> Item {
    Item { name: name.into(), status, detail: detail.into(), line }
}

fn re(s: &str) -> Regex {
    Regex::new(s).expect("valid regex")
}

static PV_RESULT: LazyLock<Regex> =
    LazyLock::new(|| re(r"^RESULT (?P<q>.+?) (?:is (?P<v>true|false)|(?P<c>cannot be proved))\.?\s*$"));
static PV_ERR: LazyLock<Regex> = LazyLock::new(|| re(r#"^File "[^"]*", line (?P<l>\d+), character"#));
static TAM_LEMMA: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"^\s*(?P<n>[A-Za-z0-9_]+) \((?P<k>all-traces|exists-trace)\): (?P<v>verified|falsified|analysis incomplete)(?P<rest>.*)$",
    )
});
static CV_PROVED: LazyLock<Regex> = LazyLock::new(|| re(r"^RESULT Proved (?P<q>.+)$"));
static CV_FAILED: LazyLock<Regex> = LazyLock::new(|| re(r"^RESULT Could not prove (?P<q>.+)$"));
static EC_ERR: LazyLock<Regex> =
    LazyLock::new(|| re(r"\[critical\] \[(?P<f>[^:\]]*): line (?P<l>\d+)[^\]]*\] (?P<m>.*)$"));
static COQ_ERR: LazyLock<Regex> = LazyLock::new(|| re(r#"^File "[^"]*", line (?P<l>\d+), characters"#));
static LEAN_MSG: LazyLock<Regex> =
    LazyLock::new(|| re(r"^[^:]+:(?P<l>\d+):(?P<c>\d+): (?P<k>error|warning)(?:\([^)]*\))?: (?P<m>.*)$"));
static FSTAR_ERR: LazyLock<Regex> = LazyLock::new(|| re(r"\((?P<f>[^()]*)\((?P<l>\d+),\d+-\d+,\d+\)\): \(Error"));
static DEEPSEC: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)result.*query\s*(?P<n>\d+)\s*:\s*(?P<m>.*)$"));
static VERUS: LazyLock<Regex> =
    LazyLock::new(|| re(r"verification results:: (?P<ok>\d+) verified, (?P<err>\d+) errors?"));

/// Parses `stdout`/`stderr` of a run into a verdict and items.
pub fn parse(kind: ParserKind, exit: Option<i32>, stdout: &str, stderr: &str) -> (Verdict, Vec<Item>) {
    let all = format!("{stdout}\n{stderr}");
    let ok = exit == Some(0);
    match kind {
        ParserKind::ProVerif => {
            let mut items = Vec::new();
            for l in all.lines() {
                if let Some(c) = PV_RESULT.captures(l.trim()) {
                    let status = match (c.name("v").map(|m| m.as_str()), c.name("c")) {
                        (Some("true"), _) => ItemStatus::Verified,
                        (Some("false"), _) => ItemStatus::Falsified,
                        _ => ItemStatus::Unknown,
                    };
                    items.push(item(&c["q"], status, l.trim(), None));
                } else if let Some(c) = PV_ERR.captures(l) {
                    items.push(item("input", ItemStatus::Error, l.trim(), c["l"].parse().ok()));
                } else if l.starts_with("Error:") {
                    items.push(item("input", ItemStatus::Error, l.trim(), None));
                }
            }
            (verdict_from(&items, ok), items)
        }
        ParserKind::Tamarin => {
            let mut items = Vec::new();
            for l in all.lines() {
                if let Some(c) = TAM_LEMMA.captures(l) {
                    let status = match &c["v"] {
                        "verified" => ItemStatus::Verified,
                        "falsified" => ItemStatus::Falsified,
                        _ => ItemStatus::Unknown,
                    };
                    let name = c["n"].to_string();
                    if !items.iter().any(|i: &Item| i.name == name) {
                        items.push(item(
                            name,
                            status,
                            format!("{} {}{}", &c["k"], &c["v"], c["rest"].trim_end()),
                            None,
                        ));
                    }
                } else if l.contains("error") && (l.contains("parse") || l.contains("unexpected")) {
                    items.push(item("input", ItemStatus::Error, l.trim(), None));
                }
            }
            (verdict_from(&items, ok), items)
        }
        ParserKind::CryptoVerif => {
            let mut items = Vec::new();
            for l in all.lines() {
                let t = l.trim();
                if let Some(c) = CV_PROVED.captures(t) {
                    items.push(item(&c["q"], ItemStatus::Verified, t, None));
                } else if let Some(c) = CV_FAILED.captures(t) {
                    items.push(item(&c["q"], ItemStatus::Unknown, t, None));
                } else if t.starts_with("Error") {
                    items.push(item("input", ItemStatus::Error, t, None));
                }
            }
            let mut v = verdict_from(&items, ok);
            if all.contains("All queries proved") && v != Verdict::Failed {
                v = Verdict::Verified;
            }
            (v, items)
        }
        ParserKind::EasyCrypt => {
            let items: Vec<Item> = all
                .lines()
                .filter_map(|l| {
                    EC_ERR.captures(l).map(|c| item("proof", ItemStatus::Error, &c["m"], c["l"].parse().ok()))
                })
                .collect();
            (if ok && items.is_empty() { Verdict::Verified } else { Verdict::Failed }, items)
        }
        ParserKind::Coq => {
            let mut items = Vec::new();
            let lines: Vec<&str> = all.lines().collect();
            for (i, l) in lines.iter().enumerate() {
                if let Some(c) = COQ_ERR.captures(l) {
                    let msg =
                        lines.iter().skip(i + 1).take(6).find(|x| x.starts_with("Error")).copied().unwrap_or("error");
                    items.push(item("script", ItemStatus::Error, msg.trim(), c["l"].parse().ok()));
                }
            }
            let admitted = all.contains("admitted") || all.contains("Admitted");
            let v = if !ok || !items.is_empty() {
                Verdict::Failed
            } else if admitted {
                Verdict::Inconclusive
            } else {
                Verdict::Verified
            };
            (v, items)
        }
        ParserKind::Lean => {
            let mut items = Vec::new();
            let mut sorry = false;
            for l in all.lines() {
                if let Some(c) = LEAN_MSG.captures(l) {
                    let status = if &c["k"] == "error" { ItemStatus::Error } else { ItemStatus::Warning };
                    if c["m"].contains("sorry") {
                        sorry = true;
                    }
                    items.push(item(&c["k"], status, &c["m"], c["l"].parse().ok()));
                }
            }
            let errors = items.iter().any(|i| i.status == ItemStatus::Error);
            let v = if !ok || errors {
                Verdict::Failed
            } else if sorry {
                Verdict::Inconclusive
            } else {
                Verdict::Verified
            };
            (v, items)
        }
        ParserKind::Isabelle => {
            let items: Vec<Item> = all
                .lines()
                .filter(|l| l.trim_start().starts_with("***"))
                .map(|l| item("theory", ItemStatus::Error, l.trim().trim_start_matches('*').trim(), None))
                .collect();
            (if ok && items.is_empty() { Verdict::Verified } else { Verdict::Failed }, items)
        }
        ParserKind::FStar => {
            let items: Vec<Item> = all
                .lines()
                .filter_map(|l| {
                    FSTAR_ERR.captures(l).map(|c| item("module", ItemStatus::Error, l.trim(), c["l"].parse().ok()))
                })
                .collect();
            let v = if ok && items.is_empty() { Verdict::Verified } else { Verdict::Failed };
            (v, items)
        }
        ParserKind::Smt => {
            let mut items = Vec::new();
            for (i, l) in stdout.lines().enumerate() {
                let t = l.trim();
                let status = match t {
                    "unsat" => ItemStatus::Verified,
                    "sat" => ItemStatus::Falsified,
                    "unknown" | "timeout" => ItemStatus::Unknown,
                    _ if t.starts_with("(error") => ItemStatus::Error,
                    _ => continue,
                };
                items.push(item(format!("check-sat {}", i + 1), status, t, None));
            }
            (verdict_from(&items, ok || !items.is_empty()), items)
        }
        ParserKind::Verifpal => {
            let mut items = Vec::new();
            for l in all.lines() {
                let t = l.trim();
                if t.contains("Result") && (t.contains("obtained") || t.contains("fail") || t.contains("can be")) {
                    items.push(item("query", ItemStatus::Falsified, t, None));
                } else if t.contains("Error") || t.contains("error:") {
                    items.push(item("input", ItemStatus::Error, t, None));
                }
            }
            let v = if all.contains("All queries pass") { Verdict::Verified } else { verdict_from(&items, ok) };
            (v, items)
        }
        ParserKind::DeepSec => {
            let mut items = Vec::new();
            for l in all.lines() {
                if let Some(c) = DEEPSEC.captures(l) {
                    let m = c["m"].to_lowercase();
                    let status = if m.contains("not") {
                        ItemStatus::Falsified
                    } else if m.contains("equivalent") {
                        ItemStatus::Verified
                    } else {
                        ItemStatus::Unknown
                    };
                    items.push(item(format!("query {}", &c["n"]), status, l.trim(), None));
                }
            }
            (verdict_from(&items, ok), items)
        }
        ParserKind::Squirrel => {
            let items: Vec<Item> = all
                .lines()
                .filter(|l| l.contains("[error") || l.contains("Error"))
                .map(|l| item("proof", ItemStatus::Error, l.trim(), None))
                .collect();
            (if ok && items.is_empty() { Verdict::Verified } else { Verdict::Failed }, items)
        }
        ParserKind::Verus => {
            let mut items = Vec::new();
            let mut v = if ok { Verdict::Verified } else { Verdict::Failed };
            if let Some(c) = VERUS.captures(&all) {
                let errs: u32 = c["err"].parse().unwrap_or(1);
                items.push(item(
                    "verification",
                    if errs == 0 { ItemStatus::Verified } else { ItemStatus::Error },
                    c.get(0).map(|m| m.as_str()).unwrap_or(""),
                    None,
                ));
                v = if errs == 0 && ok { Verdict::Verified } else { Verdict::Failed };
            }
            (v, items)
        }
        ParserKind::ExitCode => (if ok { Verdict::Verified } else { Verdict::Failed }, Vec::new()),
    }
}

fn verdict_from(items: &[Item], ok: bool) -> Verdict {
    if items.iter().any(|i| i.status == ItemStatus::Error) {
        Verdict::Failed
    } else if items.iter().any(|i| i.status == ItemStatus::Falsified) {
        Verdict::Falsified
    } else if items.iter().any(|i| i.status == ItemStatus::Unknown) {
        Verdict::Inconclusive
    } else if !items.is_empty() {
        Verdict::Verified
    } else if ok {
        Verdict::Inconclusive
    } else {
        Verdict::Failed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proverif() {
        let out = "Process 0 (that is, the initial process):\n...\nRESULT not attacker(secretA[]) is true.\nRESULT inj-event(endB(x)) ==> inj-event(beginA(x)) is false.\n";
        let (v, items) = parse(ParserKind::ProVerif, Some(0), out, "");
        assert_eq!(v, Verdict::Falsified);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].status, ItemStatus::Verified);
        let (v, _) = parse(ParserKind::ProVerif, Some(0), "RESULT not attacker(k[]) cannot be proved.\n", "");
        assert_eq!(v, Verdict::Inconclusive);
        let (v, items) = parse(
            ParserKind::ProVerif,
            Some(2),
            "File \"m.pv\", line 12, character 3 - line 12, character 9:\nError: unknown identifier\n",
            "",
        );
        assert_eq!(v, Verdict::Failed);
        assert_eq!(items[0].line, Some(12));
    }

    #[test]
    fn tamarin() {
        let out = "==============================================================================\nsummary of summaries:\n\nanalyzed: m.spthy\n\n  processing time: 1.2s\n\n  secrecy (all-traces): verified (12 steps)\n  executable (exists-trace): verified (8 steps)\n  auth (all-traces): falsified - found trace (10 steps)\n\n==============================================================================\n";
        let (v, items) = parse(ParserKind::Tamarin, Some(0), out, "");
        assert_eq!(v, Verdict::Falsified);
        assert_eq!(items.len(), 3);
        assert_eq!(items[2].name, "auth");
    }

    #[test]
    fn smt_and_others() {
        assert_eq!(parse(ParserKind::Smt, Some(0), "unsat\n", "").0, Verdict::Verified);
        assert_eq!(parse(ParserKind::Smt, Some(0), "sat\n", "").0, Verdict::Falsified);
        assert_eq!(
            parse(ParserKind::CryptoVerif, Some(0), "RESULT Proved secrecy of k\nAll queries proved.\n", "").0,
            Verdict::Verified
        );
        let (v, items) = parse(ParserKind::Lean, Some(1), "", "t.lean:3:2: error: unknown identifier 'x'\n");
        assert_eq!(v, Verdict::Failed);
        assert_eq!(items[0].line, Some(3));
        assert_eq!(
            parse(ParserKind::Lean, Some(0), "t.lean:1:8: warning: declaration uses 'sorry'\n", "").0,
            Verdict::Inconclusive
        );
        let (v, items) = parse(
            ParserKind::Coq,
            Some(1),
            "",
            "File \"./t.v\", line 4, characters 0-5:\nError: The reference x was not found.\n",
        );
        assert_eq!(v, Verdict::Failed);
        assert_eq!(items[0].detail, "Error: The reference x was not found.");
        assert_eq!(
            parse(ParserKind::EasyCrypt, Some(1), "[critical] [t.ec: line 7 (2-9)] cannot prove goal\n", "").1[0].line,
            Some(7)
        );
    }
}
