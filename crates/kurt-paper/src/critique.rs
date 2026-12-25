//! Knowledge-base critique of a paper: facts, claim checks, advice and
//! research directions. Everything returned here is either a kernel-checked
//! derivation or explicitly marked as unknown to the knowledge base.

use std::collections::{BTreeMap, BTreeSet};

use kurt_kb::maps::{clause, noun, sentence};
use kurt_kb::reason::{Proof, decide, prove};
use kurt_kb::verdict::denial;
use kurt_kb::{AdviceTemplate, Kind, KnowledgeBase, Severity, Words};
use kurt_kernel::Term;
use kurt_logic::Model;
use serde::Serialize;

use crate::claims::{Claim, Piece, claim_sources, push};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    /// The knowledge base derives what the statement says.
    Known,
    /// A known result speaks against it: a black-box separation (so that it
    /// takes other techniques), or an attack on the very scheme.
    Separated,
    /// The knowledge base can neither derive nor refute it.
    Open,
}

#[derive(Clone, Debug, Serialize)]
pub struct ClaimCheck {
    pub source: String,
    pub target: String,
    pub status: CheckStatus,
    pub severity: Severity,
    pub note: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proof: Option<Proof>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ClaimReport {
    pub claim: Claim,
    /// The claim as it was read, piece by piece.
    pub reading: Vec<Piece>,
    pub sources: Vec<String>,
    pub checks: Vec<ClaimCheck>,
}

/// A concept and what it is called.
#[derive(Clone, Debug, Serialize)]
pub struct Named {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct CitedRef {
    pub key: String,
    pub citation: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct AdviceItem {
    pub key: String,
    pub title: String,
    pub severity: Severity,
    pub category: String,
    pub text: String,
    pub term: String,
    pub refs: Vec<CitedRef>,
    pub proof: Proof,
    /// The proofs for the others when the advice lists several.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub more: Vec<Proof>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Direction {
    pub kind: String,
    pub title: String,
    pub text: String,
    pub concepts: Vec<Named>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proof: Option<Proof>,
}

/// A symbol for a claim id such as `theorem-3.1` → `theorem_3_1`.
pub fn claim_symbol(element: &str) -> String {
    let mut s: String =
        element.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect();
    if !s.chars().next().is_some_and(|c| c.is_ascii_lowercase()) {
        s.insert_str(0, "claim_");
    }
    s
}

pub(crate) fn atom(p: &str, args: &[&str]) -> Term {
    Term::app(p, args.iter().map(|a| Term::sym(a)).collect())
}

fn atom_str(p: &str, args: &[&str]) -> String {
    format!("{p}({})", args.join(", "))
}

/// Checks a claim against what is known of the things it speaks of.
pub fn check_claim(kb: &KnowledgeBase, claim: &Claim) -> ClaimReport {
    let sources = claim_sources(kb, &claim.given(kb));
    let mut checks: Vec<ClaimCheck> = claim.achieves.iter().filter_map(|p| made_from(kb, claim, &sources, p)).collect();
    checks.extend(set_apart(kb, claim));
    let of_schemes: Vec<ClaimCheck> = claim.subjects.iter().flat_map(|c| scheme_checks(kb, claim, c)).collect();
    // That others are possible says nothing of the scheme.
    checks.retain(|c| c.status == CheckStatus::Separated || of_schemes.iter().all(|s| s.target != c.target));
    checks.extend(of_schemes);
    checks.extend(notion_checks(kb, claim));
    // What speaks against the statement comes first.
    checks.sort_by_key(|c| c.status != CheckStatus::Separated);
    ClaimReport { claim: claim.clone(), reading: claim.reading(kb), sources, checks }
}

const CONSISTENT: &str = "Consistent with known results";
const OTHERWISE: &str = "Known results say otherwise";
const SETTLED: &str = "Known results settle this";
const OPEN_TOO: &str = "Open as far as Kurt knows, too.";

/// What a statement assumes, as far as it matters for one thing that it makes
/// of it.
struct Given<'a> {
    kb: &'a KnowledgeBase,
    ids: Vec<String>,
    words: Words,
}

impl<'a> Given<'a> {
    fn new(kb: &'a KnowledgeBase, claim: &Claim, sources: &[String], p: &str) -> Option<Self> {
        let mut ids = claim.given(kb);
        // One that gives the others speaks for all, and one may be enough.
        let one = ids
            .iter()
            .position(|z| sources.contains(z))
            .or_else(|| ids.iter().position(|z| kb.holds(&atom("implies", &[z, p]))));
        if let Some(i) = one {
            ids = vec![ids.swap_remove(i)];
        }
        if ids.is_empty() || ids.iter().any(|z| z == p) {
            return None;
        }
        let words: Vec<Words> = ids.iter().map(|z| Words::of(kb, &Term::sym(z))).collect();
        Some(Given { kb, words: Words::listed(&words, "and"), ids })
    }

    /// "one-way functions already yield digital signatures".
    fn yields(&self, already: &str, p: &str) -> String {
        let together = if self.ids.len() > 1 { "together " } else { "" };
        let verb = match (is_assumption(self.kb, p), self.words.many) {
            (true, false) => "implies",
            (true, true) => "imply",
            (false, false) => "yields",
            (false, true) => "yield",
        };
        format!("{} {together}{already}{verb} {}", self.words.noun, name(self.kb, p))
    }

    /// A proof that `p` can be had from it.
    fn proof_of(&self, p: &str) -> Option<Proof> {
        let (kb, base) = (self.kb, self.kb.base());
        let direct = self.ids.iter().find_map(|z| decide(kb, base, &atom("implies", &[z, p])).proof);
        direct.or_else(|| {
            let hyps: Vec<Term> = self.ids.iter().map(|z| atom("holds", &[z])).collect();
            decide(kb, &kb.model_with(&hyps).ok()?, &atom("holds", &[p])).proof
        })
    }

    /// "black-box construction of key agreement from one-way functions".
    fn way_to(&self, kind: &str, p: &str) -> String {
        // Nobody constructs an assumption.
        let made = if is_assumption(self.kb, p) { "proof" } else { "construction" };
        format!("{kind}{made} of {} from {}", name(self.kb, p), self.words.noun)
    }

    /// A proof that no black-box construction gives `p`: not from what is
    /// given or, in the words of the first part, not even from more.
    fn bar_to(&self, p: &str) -> Option<(String, Option<Proof>)> {
        let kb = self.kb;
        let bar = |z: &str| decide(kb, kb.base(), &atom("bb_separated", &[z, p])).proof;
        if let [z] = self.ids.as_slice() {
            return bar(z).map(|proof| (String::new(), Some(proof)));
        }
        // What gives all of it by black-box constructions, and not `p`.
        let above = kb.concepts().iter().filter(|z| self.ids.iter().all(|a| kb.bb_implies(&z.id, a)));
        let (z, proof) = above.into_iter().find_map(|z| Some((z, bar(&z.id)?)))?;
        let z = Words::of(kb, &Term::sym(&z.id));
        let gives = if z.many { "give" } else { "gives" };
        let all = if self.ids.len() > 2 { "them all" } else { "both" };
        Some((format!(", not even from {}, which {gives} {all}", z.noun), Some(proof)))
    }
}

fn is_assumption(kb: &KnowledgeBase, id: &str) -> bool {
    kb.concept(id).is_some_and(|c| c.kind == Kind::Assumption)
}

/// A concept as it is spoken of within a sentence.
fn name(kb: &KnowledgeBase, id: &str) -> String {
    noun(kb, &Term::sym(id)).0
}

/// What is known of `p` from what the statement assumes.
fn made_from(kb: &KnowledgeBase, claim: &Claim, sources: &[String], p: &str) -> Option<ClaimCheck> {
    let given = Given::new(kb, claim, sources, p)?;
    let check = |status, severity, note, proof| {
        Some(ClaimCheck { source: given.ids.join(" + "), target: p.to_string(), status, severity, note, proof })
    };
    let bb = claim.black_box == Some(true);
    let kind = if bb { "black-box " } else { "" };
    let more = asked_for(kb, claim, p);
    let known = given.proof_of(p).filter(|_| more.is_empty());
    let bar = given.bar_to(p);
    let none = |even: &str| format!("there is no {}{even}", given.way_to("black-box ", p));

    if claim.open {
        // "It is not known whether P follows from Z."
        return match (known, bar) {
            (Some(proof), _) => {
                let note = format!("{SETTLED}: {}.", given.yields("", p));
                check(CheckStatus::Known, Severity::Suggestion, note, Some(proof))
            }
            (None, Some((even, proof))) if bb => {
                check(CheckStatus::Known, Severity::Suggestion, format!("{SETTLED}: {}.", none(&even)), proof)
            }
            (None, Some((even, proof))) => {
                let note = format!("{OPEN_TOO} What is known is that {}.", none(&even));
                check(CheckStatus::Open, Severity::Info, note, proof)
            }
            (None, None) => check(CheckStatus::Open, Severity::Info, OPEN_TOO.into(), None),
        };
    }

    if claim.negative {
        // "There is no black-box construction of P from Z."
        if let Some((even, proof)) = bar {
            return if bb {
                check(CheckStatus::Known, Severity::Info, format!("{CONSISTENT}: {}.", none(&even)), proof)
            } else {
                let note =
                    format!("What is known is that {}. The statement, as it reads here, speaks of any.", none(&even));
                check(CheckStatus::Open, Severity::Suggestion, note, proof)
            };
        }
        // Words that were passed over may say what is meant: "with few calls".
        if !claim.plain || !more.is_empty() {
            return None;
        }
        let construction = given.ids.iter().find_map(|z| decide(kb, kb.base(), &atom("implies_bb", &[z, p])).proof);
        let (against, how) = match construction {
            Some(proof) => (Some(proof), ", by a black-box construction"),
            None => (known.filter(|_| !bb), ""),
        };
        return if let Some(proof) = against {
            let note = format!("{OTHERWISE}: {}{how}.", given.yields("", p));
            check(CheckStatus::Separated, Severity::Warning, note, Some(proof))
        } else {
            let note = format!(
                "The knowledge base has neither a {} nor a result against one: a new separation, or one Kurt does not know yet.",
                given.way_to(kind, p)
            );
            check(CheckStatus::Open, Severity::Suggestion, note, None)
        };
    }

    if let Some((even, proof)) = bar {
        return if bb {
            let note = format!("The claim advertises a {}, but there is none{even}.", given.way_to(kind, p));
            check(CheckStatus::Separated, Severity::Critical, note, proof)
        } else {
            let note =
                format!("{}; the proof must be non-black-box or use more than it states.", sentence(&none(&even)));
            check(CheckStatus::Separated, Severity::Warning, note, proof)
        };
    }
    if let Some(proof) = known {
        let note = format!("{CONSISTENT}: {}.", given.yields("already ", p));
        return check(CheckStatus::Known, Severity::Info, note, Some(proof));
    }
    if let Some(proof) = given.proof_of(p) {
        // Something stronger may be what is asked for: IND-CCA1 encryption.
        let has = |q: &str| more.iter().all(|n| kb.holds(&atom("has_notion", &[q, n])));
        let refined = kb.concepts().iter().filter(|q| q.refines.as_ref().is_some_and(|r| r.base == p) && has(&q.id));
        if let Some((q, proof)) = refined.into_iter().find_map(|q| Some((q, given.proof_of(&q.id)?))) {
            let note = format!("{CONSISTENT}: {}.", given.yields("already ", &q.id));
            return check(CheckStatus::Known, Severity::Info, note, Some(proof));
        }
        let notions: Vec<Words> = more.iter().map(|n| Words::of(kb, &Term::sym(n))).collect();
        let note = format!(
            "Kurt knows {} from {}, but has none on record that achieves {}.",
            name(kb, p),
            given.words.noun,
            Words::listed(&notions, "and").noun
        );
        return check(CheckStatus::Open, Severity::Suggestion, note, Some(proof));
    }
    let note = format!(
        "The knowledge base neither derives nor refutes {} from {}: a new implication, or one Kurt does not know yet.",
        name(kb, p),
        given.words.noun
    );
    check(CheckStatus::Open, Severity::Suggestion, note, None)
}

/// "There is a black-box separation between key agreement and one-way
/// functions", where nothing says which of them comes first.
fn set_apart(kb: &KnowledgeBase, claim: &Claim) -> Option<ClaimCheck> {
    let (([a, b], []) | ([], [a, b])) = (claim.achieves.as_slice(), claim.assumptions.as_slice()) else {
        return None;
    };
    if !claim.negative || claim.open {
        return None;
    }
    let ways = [(a, b), (b, a)].map(|(x, y)| (x, y, atom("bb_separated", &[x, y])));
    let (x, y, t) = ways.into_iter().find(|(_, _, t)| kb.holds(t))?;
    Some(ClaimCheck {
        source: x.clone(),
        target: y.clone(),
        status: CheckStatus::Known,
        severity: Severity::Info,
        note: format!("{CONSISTENT}: there is {}.", clause(kb, &t)),
        proof: decide(kb, kb.base(), &t).proof,
    })
}

/// The notions that the statement asks of the primitive `p` and that not
/// every `p` has: SUF-CMA of digital signatures. Nothing, where no notion of
/// `p` is on record.
fn asked_for(kb: &KnowledgeBase, claim: &Claim, p: &str) -> Vec<String> {
    if facts_about(kb, "has_notion", p).is_empty() {
        return Vec::new();
    }
    let more = |n: &&String| same_field(kb, n, p) && !kb.holds(&atom("has_notion", &[p, n]));
    claim.notions.iter().filter(more).cloned().collect()
}

/// Whether two concepts are filed under a common heading.
fn same_field(kb: &KnowledgeBase, a: &str, b: &str) -> bool {
    let (Some(a), Some(b)) = (kb.concept(a), kb.concept(b)) else { return false };
    a.tags.iter().any(|t| b.tags.contains(t))
}

/// The arguments `b` of base facts `pred(c, b)`.
fn facts_about(kb: &KnowledgeBase, pred: &str, c: &str) -> Vec<String> {
    let subject = Term::sym(c);
    let mut out = Vec::new();
    for e in kb.base().entries() {
        if e.atom.functor() == Some((pred, 2)) && e.atom.args()[0] == subject {
            let Term::Sym(b) = &e.atom.args()[1] else { continue };
            push(&mut out, b);
        }
    }
    out
}

/// A construction, and what its known proofs take.
struct Scheme<'a> {
    kb: &'a KnowledgeBase,
    id: &'a str,
    /// What a proof reduces to; any of them will do.
    bases: Vec<String>,
    /// Where a proof lives; again, any of them.
    models: Vec<String>,
}

impl<'a> Scheme<'a> {
    fn new(kb: &'a KnowledgeBase, id: &'a str) -> Self {
        Scheme { kb, id, bases: facts_about(kb, "based_on", id), models: facts_about(kb, "proved_in", id) }
    }

    /// That it achieves `x`, a primitive or a notion.
    fn attains(&self, x: &str) -> Term {
        let primitive = self.kb.concept(x).is_some_and(|c| c.kind == Kind::Primitive);
        atom(if primitive { "achieves" } else { "has_notion" }, &[self.id, x])
    }

    fn check(&self, x: &str, status: CheckStatus, severity: Severity, note: String, of: &Term) -> ClaimCheck {
        let proof = decide(self.kb, self.kb.base(), of).proof;
        ClaimCheck { source: self.id.into(), target: x.into(), status, severity, note, proof }
    }

    /// "decision linear or symmetric external Diffie-Hellman".
    fn any_of(&self, ids: &[String]) -> String {
        Words::listed(&ids.iter().map(|x| Words::of(self.kb, &Term::sym(x))).collect::<Vec<_>>(), "or").noun
    }

    /// "Schnorr signatures are digital signatures under discrete logarithm in
    /// the random oracle model": all that is known, on one line.
    fn record(&self, x: &str) -> String {
        let mut text = clause(self.kb, &self.attains(x));
        for (how, what) in [("under", &self.bases), ("in", &self.models)] {
            if !what.is_empty() {
                text = format!("{text} {how} {}", self.any_of(what));
            }
        }
        text
    }

    /// What the scheme is known to achieve of what the statement speaks of.
    fn targets(&self, claim: &Claim) -> Vec<String> {
        let kb = self.kb;
        let has = |p: &String, n: &String| kb.holds(&atom("has_notion", &[p, n]));
        let implies = |p: &String, q: &String| kb.holds(&atom("implies", &[p, q]));
        let above = |p: &String, q: &String| implies(p, q) && !implies(q, p);
        let all = facts_about(kb, "achieves", self.id);
        let mut out: Vec<String> = claim.achieves.iter().filter(|p| all.contains(p)).cloned().collect();
        for n in claim.notions.iter().filter(|n| !claim.achieves.iter().any(|p| has(p, n))) {
            // "Regev encryption is IND-CPA secure" says nothing of sums: the
            // weakest that has the notion is what is meant.
            let with: Vec<&String> = all.iter().filter(|p| has(p, n)).collect();
            let weakest = with.iter().find(|p| !with.iter().any(|q| above(p, q)));
            match weakest {
                Some(p) => push(&mut out, p),
                None if kb.holds(&self.attains(n)) => push(&mut out, n),
                None => {}
            }
        }
        // "The Schnorr signature scheme is secure", and not "is
        // leakage-resilient", of which Kurt does not know the word.
        if claim.achieves.is_empty() && claim.notions.is_empty() && claim.outright {
            out = all;
        }
        // A zkSNARK is a SNARK.
        let spoken: Vec<String> = out.clone();
        out.retain(|q| !spoken.iter().any(|p| above(p, q)));
        out
    }

    /// Whether the statement names the model that a known proof lives in.
    fn is_in_model(&self, claim: &Claim) -> bool {
        let names = |m: &str| claim.models.iter().any(|x| x == m);
        let known_in = |m: &String| match m.as_str() {
            // The standard model goes without saying.
            "standard_model" => true,
            // Every generic adversary is algebraic; a classical one is quantum.
            "agm" => names("agm") || names("ggm"),
            "rom" => names("rom") || names("random_oracle"),
            "qrom" => names("qrom") || names("rom") || names("random_oracle"),
            m => names(m),
        };
        self.models.is_empty() || self.models.iter().any(known_in)
    }

    /// The known proof that the scheme achieves `x`, beside the statement.
    fn proven(&self, claim: &Claim, x: &str) -> ClaimCheck {
        let kb = self.kb;
        let attains = self.attains(x);
        let it = clause(kb, &attains);
        // The assumption of a known proof must follow from one that the
        // statement makes. In the generic group model none is needed.
        let met = self.bases.iter().find_map(|b| {
            let gives = |a: &&String| *a == b || kb.holds(&atom("implies", &[a, b]));
            claim.assumptions.iter().find(gives).map(|a| (a, b))
        });
        let generic = claim.models.iter().any(|m| m == "ggm") && self.models.iter().any(|m| m == "ggm");
        let needs_none = self.bases.is_empty() || generic && claim.assumptions.is_empty();
        let left_out = claim.assumptions.is_empty() && !needs_none;
        let as_said = self.is_in_model(claim) && (met.is_some() || needs_none || left_out);
        if claim.open {
            return if as_said {
                let note = format!("{SETTLED}: {}.", self.record(x));
                self.check(x, CheckStatus::Known, Severity::Suggestion, note, &attains)
            } else {
                let note = format!("{OPEN_TOO} What is known is that {}.", self.record(x));
                self.check(x, CheckStatus::Open, Severity::Info, note, &attains)
            };
        }
        let bases = self.any_of(&self.bases);
        let place = match (generic, self.models.is_empty()) {
            (true, _) => format!(" in {}", name(kb, "ggm")),
            (false, true) => String::new(),
            (false, false) => format!(" in {}", self.any_of(&self.models)),
        };
        if !self.is_in_model(claim) {
            let note = format!(
                "The known proof that {it} lives in {}, which the statement does not name: a proof without it would be a new result, or the model is implicit.",
                self.any_of(&self.models)
            );
            self.check(x, CheckStatus::Open, Severity::Warning, note, &attains)
        } else if let Some((a, b)) = met {
            let from = atom("construction_from", &[self.id, x, a]);
            let known = if kb.holds(&from) { &from } else { &attains };
            let note = format!("{CONSISTENT}: {it}, with a proof that reduces to {}{place}.", name(kb, b));
            self.check(x, CheckStatus::Known, Severity::Info, note, known)
        } else if needs_none {
            self.check(x, CheckStatus::Known, Severity::Info, format!("{CONSISTENT}: {it}{place}."), &attains)
        } else if left_out {
            let note = format!("{CONSISTENT}: {it} under {bases}, which the statement leaves out.");
            self.check(x, CheckStatus::Known, Severity::Suggestion, note, &attains)
        } else {
            let note = format!(
                "{} under {bases}, which the statement's assumptions do not imply: a weaker assumption than the known proof, or an assumption left implicit.",
                sentence(&it)
            );
            self.check(x, CheckStatus::Open, Severity::Suggestion, note, &attains)
        }
    }
}

/// Claims about a named construction ("the Schnorr signature scheme is EUF-CMA
/// secure under DL in the ROM") are checked against what the knowledge base
/// records of it: what it achieves and what it is known to lack, what its
/// proof reduces to, and the model the proof lives in.
fn scheme_checks(kb: &KnowledgeBase, claim: &Claim, c: &str) -> Vec<ClaimCheck> {
    let mut out: Vec<ClaimCheck> = Vec::new();
    let scheme = Scheme::new(kb, c);
    let holds = |t: &Term| kb.holds(t);
    // Whether the statement is about the scheme as it is, and nothing else.
    let of_it = claim.plain && claim.subjects.len() == 1;

    // "ElGamal is not IND-CCA2 secure."
    for n in claim.denied.iter().filter(|_| !claim.open) {
        let (lacks, attains) = (atom("lacks", &[c, n]), scheme.attains(n));
        if holds(&lacks) {
            let note = format!("{CONSISTENT}: {}.", clause(kb, &lacks));
            out.push(scheme.check(n, CheckStatus::Known, Severity::Info, note, &lacks));
        } else if of_it && !scheme.bases.is_empty() && holds(&attains) {
            let note = format!("{}. The statement would refute that.", sentence(&scheme.record(n)));
            out.push(scheme.check(n, CheckStatus::Open, Severity::Warning, note, &attains));
        }
    }
    let says_nothing = claim.achieves.is_empty() && claim.notions.is_empty();
    // "ElGamal encryption is not secure": true in one sense, false in another.
    if claim.negative && claim.outright && of_it && says_nothing && claim.denied.is_empty() && !claim.open {
        // Not IND-CPA, and so not IND-CCA2 either: the weakest say it all.
        let all = facts_about(kb, "lacks", c);
        let gives = |p: &String, q: &String| ["implies", "notion_implies"].iter().any(|r| holds(&atom(r, &[p, q])));
        let above = |p: &String, q: &String| gives(p, q) && !gives(q, p);
        let lacks: Vec<String> = all.iter().filter(|p| !all.iter().any(|q| above(p, q))).cloned().collect();
        let attained = scheme.targets(claim);
        if let Some(l) = lacks.first() {
            let (subject, many) = noun(kb, &Term::sym(c));
            let mut note = format!(
                "{CONSISTENT} in one sense: {subject} {} not achieve {}.",
                if many { "do" } else { "does" },
                scheme.any_of(&lacks)
            );
            if let Some(a) = attained.first() {
                note = format!("{note} But {}, so the statement should name the notion it denies.", scheme.record(a));
            }
            out.push(scheme.check(l, CheckStatus::Known, Severity::Suggestion, note, &atom("lacks", &[c, l])));
        } else if let Some(a) = attained.first().filter(|_| !scheme.bases.is_empty()) {
            let note = format!("{}. The statement would refute that.", sentence(&scheme.record(a)));
            out.push(scheme.check(a, CheckStatus::Open, Severity::Warning, note, &scheme.attains(a)));
        }
    }
    let only_denies = says_nothing && !claim.denied.is_empty();
    if !claim.open && (claim.negative || only_denies) {
        return out;
    }

    // "ElGamal is IND-CCA2 secure."
    let mut settled: Vec<&String> = Vec::new();
    let asks: &[String] = if claim.open { &claim.denied } else { &[] };
    for x in claim.achieves.iter().chain(&claim.notions).chain(asks) {
        let Some(t) = denial(kb.base(), &scheme.attains(x)) else { continue };
        settled.push(x);
        // "The Fujisaki-Okamoto transform of ElGamal is IND-CCA2 secure."
        let another = |o: &&String| *o != c && holds(&Scheme::new(kb, o).attains(x));
        if claim.subjects.iter().any(|o| another(&o)) {
            continue;
        }
        // Of a scheme that is IND-CCA2 secure as a notion and as a primitive.
        if out.iter().any(|o| o.proof.as_ref().is_some_and(|p| p.goal == t)) {
            continue;
        }
        let known = clause(kb, &t);
        out.push(if !of_it {
            let note = format!("{}. The statement may speak of a variant, or of a weaker notion.", sentence(&known));
            scheme.check(x, CheckStatus::Open, Severity::Suggestion, note, &t)
        } else if claim.open {
            scheme.check(x, CheckStatus::Known, Severity::Suggestion, format!("{SETTLED}: {known}."), &t)
        } else {
            scheme.check(x, CheckStatus::Separated, Severity::Warning, format!("{OTHERWISE}: {known}."), &t)
        });
    }

    // "The Schnorr signature scheme is EUF-CMA secure": the primitive is in
    // the construction's name, and the claim is that it achieves it.
    let targets = scheme.targets(claim);
    out.extend(targets.iter().filter(|x| !settled.contains(x)).map(|x| scheme.proven(claim, x)));

    // What Kurt has no record of, among the notions that are asked of such
    // schemes. That it can be had from the assumptions is another matter.
    let achieves = facts_about(kb, "achieves", c);
    for n in claim.notions.iter().filter(|n| of_it && claim.achieves.is_empty() && !settled.contains(n)) {
        let t = scheme.attains(n);
        if holds(&t) || targets.iter().any(|p| holds(&atom("has_notion", &[p, n]))) {
            continue;
        }
        if achieves.iter().any(|p| same_field(kb, n, p)) {
            let (severity, note) = if claim.open {
                (Severity::Info, OPEN_TOO.to_string())
            } else {
                let whether = clause(kb, &t);
                let note = format!(
                    "Kurt has nothing on record on whether {whether}: a new result, or one Kurt does not know yet."
                );
                (Severity::Suggestion, note)
            };
            out.push(scheme.check(n, CheckStatus::Open, severity, note, &t));
        }
    }
    out
}

/// What a statement says of primitives and notions in general: "Fully
/// homomorphic encryption cannot be IND-CCA2 secure", "IND-CPA security does
/// not imply IND-CCA2 security".
fn notion_checks(kb: &KnowledgeBase, claim: &Claim) -> Vec<ClaimCheck> {
    let mut out = Vec::new();
    if !claim.subjects.is_empty() || !claim.uses.is_empty() {
        return out;
    }
    let mut check = |x: &str, y: &str, fact: &str, as_said: bool| {
        let t = atom(fact, &[x, y]);
        let d = decide(kb, kb.base(), &t);
        // An alarm needs a statement that is understood in full.
        if !d.holds || !as_said && !claim.plain {
            return;
        }
        let (status, severity, how) = match (claim.open, as_said) {
            (true, _) => (CheckStatus::Known, Severity::Suggestion, SETTLED),
            (false, true) => (CheckStatus::Known, Severity::Info, CONSISTENT),
            (false, false) => (CheckStatus::Separated, Severity::Warning, OTHERWISE),
        };
        let note = format!("{how}: {}.", clause(kb, &t));
        out.push(ClaimCheck { source: x.into(), target: y.into(), status, severity, note, proof: d.proof });
    };
    for p in &claim.achieves {
        for n in &claim.denied {
            check(p, n, "lacks", true);
        }
        for n in &claim.notions {
            check(p, n, "lacks", claim.negative);
        }
    }
    // "A scheme that is IND-CPA but not IND-CCA2 secure."
    for n in &claim.notions {
        for d in &claim.denied {
            check(n, d, "notion_separated", true);
            check(n, d, "notion_implies", false);
        }
    }
    // "IND-CPA security implies ...", and no scheme in sight.
    let (premise, given) = kb.lexicon().find(&claim.premise);
    if let [m] = given.as_slice()
        && kb.concept(&m.concept).is_some_and(|c| c.kind == Kind::Notion)
        && (claim.open || [&premise[..m.start], &premise[m.end..]].concat().split_whitespace().all(|w| w == "security"))
    {
        for n in &claim.notions {
            check(&m.concept, n, "notion_implies", !claim.negative);
            check(&m.concept, n, "notion_separated", claim.negative);
        }
    }
    out
}

/// Renders every `advise(T)` fact of `model` with its template.
pub fn advice(kb: &KnowledgeBase, model: &Model) -> Vec<AdviceItem> {
    let mut found: Vec<(&AdviceTemplate, Vec<(&Term, usize)>)> = Vec::new();
    let mut seen = BTreeSet::new();
    for (id, e) in model.entries().iter().enumerate() {
        let Some(("advise", 1)) = e.atom.functor() else { continue };
        let t = &e.atom.args()[0];
        if !seen.insert(t.clone()) {
            continue;
        }
        let Some(tpl) = t.functor().and_then(|(key, _)| kb.advice_templates().get(key)) else { continue };
        let but_last = |t: &Term| t.args().split_last().map(|(_, init)| init.to_vec());
        let same = |(other, terms): &&mut (&AdviceTemplate, Vec<(&Term, usize)>)| {
            tpl.list.is_some() && other.key == tpl.key && but_last(terms[0].0) == but_last(t)
        };
        match found.iter_mut().find(same) {
            Some((_, terms)) => terms.push((t, id)),
            None => found.push((tpl, vec![(t, id)])),
        }
    }
    let mut out = Vec::new();
    for (tpl, terms) in found {
        let (t, id) = terms[0];
        let mut args: Vec<Words> = t.args().iter().map(|a| Words::of(kb, a)).collect();
        if let (Some(with), Some(last)) = (&tpl.list, args.last_mut()) {
            let all: Vec<Words> = terms.iter().filter_map(|(t, _)| Some(Words::of(kb, t.args().last()?))).collect();
            *last = Words::listed(&all, with);
        }
        let refs = tpl
            .refs
            .iter()
            .filter_map(|r| kb.reference(r).map(|x| CitedRef { key: r.clone(), citation: x.citation() }))
            .collect();
        out.push(AdviceItem {
            key: tpl.key.clone(),
            title: AdviceTemplate::fill(&tpl.title, &args),
            severity: tpl.severity,
            category: tpl.category.clone(),
            text: AdviceTemplate::fill(&tpl.text, &args),
            term: t.pretty(),
            refs,
            proof: prove(kb, model, id),
            more: terms[1..].iter().map(|(_, id)| prove(kb, model, *id)).collect(),
        });
    }
    out.sort_by(|a, b| b.severity.cmp(&a.severity).then(a.title.cmp(&b.title)));
    out
}

/// Research directions suggested by the claims and the concepts mentioned.
pub fn directions(kb: &KnowledgeBase, claims: &[ClaimReport], mentioned: &[String]) -> Vec<Direction> {
    let base = kb.base();
    let mut out = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let title = |id: &str| kb.display(&Term::sym(id));
    let name = |id: &str| noun(kb, &Term::sym(id)).0;
    let named = |id: &str| Named { id: id.to_string(), name: title(id) };

    // What cannot be is not to be had from less.
    for r in claims.iter().filter(|r| !r.claim.negative && !r.claim.open) {
        for a in &r.claim.assumptions {
            if kb.concept(a).is_none_or(|c| c.kind != Kind::Assumption) {
                continue;
            }
            for t in base.facts_of("implies", 2) {
                let (Term::Sym(x), Term::Sym(b)) = (&t.args()[0], &t.args()[1]) else { continue };
                if x.as_ref() != a.as_str() || kb.concept(b).is_none_or(|c| c.kind != Kind::Assumption) {
                    continue;
                }
                for p in &r.claim.achieves {
                    let key = format!("weaker:{b}:{p}");
                    if !seen.insert(key) {
                        continue;
                    }
                    let known = base.holds(&atom("implies", &[b, p]));
                    let sep = base.holds(&atom("bb_separated", &[b, p]));
                    let verdict = if known {
                        "already known"
                    } else if sep {
                        "ruled out for black-box constructions"
                    } else {
                        "not known to Kurt: a candidate research question"
                    };
                    out.push(Direction {
                        kind: "weaker_assumption".into(),
                        title: format!("{} from the weaker {}?", sentence(&name(p)), name(b)),
                        text: format!(
                            "{} implies {}, so basing {} on {} would strengthen the result ({verdict}).",
                            title(a),
                            name(b),
                            name(p),
                            name(b)
                        ),
                        concepts: vec![named(b), named(p)],
                        proof: None,
                    });
                }
            }
        }
        for n in &r.claim.notions {
            for t in base.facts_of("notion_implies", 2) {
                let (Term::Sym(m), Term::Sym(x)) = (&t.args()[0], &t.args()[1]) else { continue };
                if x.as_ref() != n.as_str() || r.claim.notions.iter().any(|k| k == m.as_ref()) {
                    continue;
                }
                // Nor what the scheme, or any of its kind, is known to lack.
                let lacked = |x: &String| {
                    let primitive = kb.concept(m).is_some_and(|c| c.kind == Kind::Primitive);
                    let t = atom(if primitive { "achieves" } else { "has_notion" }, &[x, m]);
                    denial(base, &t).is_some()
                };
                if r.claim.subjects.iter().chain(&r.claim.achieves).any(lacked) {
                    continue;
                }
                let key = format!("notion:{m}");
                if !seen.insert(key) {
                    continue;
                }
                out.push(Direction {
                    kind: "stronger_notion".into(),
                    title: format!("Strengthen {} to {}?", name(n), name(m)),
                    text: format!(
                        "{} implies {}; achieving the stronger notion would subsume the result.",
                        title(m),
                        name(n)
                    ),
                    concepts: vec![named(m), named(n)],
                    proof: None,
                });
            }
        }
        for p in &r.claim.achieves {
            let owf_sep = base.holds(&atom("bb_separated", &["owf", p]));
            let owf_known = base.holds(&atom("implies", &["owf", p]));
            let key = format!("minimal:{p}");
            if owf_sep || owf_known || !seen.insert(key) {
                continue;
            }
            let many = noun(kb, &Term::sym(p)).1;
            out.push(Direction {
                kind: "minimal_assumption".into(),
                title: format!("{} {} in Minicrypt?", if many { "Are" } else { "Is" }, name(p)),
                text: format!(
                    "Kurt knows neither a construction of {} from one-way functions nor a black-box separation. Settling this places the primitive in Impagliazzo's map.",
                    name(p)
                ),
                concepts: vec![named("owf"), named(p)],
                proof: None,
            });
        }
        for p in &r.claim.achieves {
            for t in base.facts_of("achieves", 2) {
                let (Term::Sym(c), Term::Sym(x)) = (&t.args()[0], &t.args()[1]) else { continue };
                if x.as_ref() != p.as_str() || mentioned.iter().any(|m| m == c.as_ref()) {
                    continue;
                }
                let key = format!("related:{c}");
                if !seen.insert(key) {
                    continue;
                }
                out.push(Direction {
                    kind: "related_construction".into(),
                    title: format!("Compare with {}", name(c)),
                    text: format!("{} is another known instance of {}.", title(c), name(p)),
                    concepts: vec![named(c), named(p)],
                    proof: base.lookup(t).map(|id| prove(kb, base, id)),
                });
            }
        }
    }

    let mentioned_set: BTreeSet<&String> = mentioned.iter().collect();
    let mut questions: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for t in base.facts_of("concerns", 2) {
        let (Term::Sym(q), Term::Sym(c)) = (&t.args()[0], &t.args()[1]) else { continue };
        if mentioned_set.contains(&c.to_string()) {
            questions.entry(q.to_string()).or_default().push(c.to_string());
        }
    }
    for (q, cs) in questions {
        let Some(concept) = kb.concept(&q) else { continue };
        out.push(Direction {
            kind: "open_question".into(),
            title: concept.name.clone(),
            text: concept.summary.clone(),
            concepts: std::iter::once(&q).chain(&cs).map(|id| named(id)).collect(),
            proof: None,
        });
    }
    out
}

pub(crate) fn hypothesis_strings(facts: &[(String, Vec<String>)]) -> Vec<String> {
    facts.iter().map(|(p, args)| atom_str(p, &args.iter().map(String::as_str).collect::<Vec<_>>())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::claims::extract_claim;

    fn check(statement: &str) -> Vec<ClaimCheck> {
        let kb = KnowledgeBase::load().unwrap();
        let claim = extract_claim(&kb, "theorem-1", statement);
        check_claim(&kb, &claim).checks
    }

    /// A statement, and for each check its status, severity and the start of
    /// its note.
    type Judged<'a> = (&'a str, &'a [(CheckStatus, Severity, &'a str)]);

    #[test]
    fn statements_are_judged_for_what_they_say() {
        use CheckStatus::{Known, Open, Separated};
        use Severity::{Critical, Info, Suggestion, Warning};
        let kb = KnowledgeBase::load().unwrap();
        let expected: &[Judged] = &[
            (
                "There is no fully black-box construction of key agreement from one-way functions.",
                &[(
                    Known,
                    Info,
                    "Consistent with known results: there is no black-box construction of key agreement from one-way functions.",
                )],
            ),
            (
                "One-way functions do not imply key agreement in a black-box way.",
                &[(
                    Known,
                    Info,
                    "Consistent with known results: there is no black-box construction of key agreement from one-way functions.",
                )],
            ),
            (
                "Pseudorandom functions cannot be constructed from one-way functions.",
                &[(
                    Separated,
                    Warning,
                    "Known results say otherwise: one-way functions yield pseudorandom functions, by a black-box construction.",
                )],
            ),
            (
                "Assuming one-way functions, there is a black-box construction of key agreement.",
                &[(
                    Separated,
                    Critical,
                    "The claim advertises a black-box construction of key agreement from one-way functions, but there is none.",
                )],
            ),
            (
                "There is a black-box construction of key agreement from SNARKs and collision-resistant hash functions.",
                &[(
                    Separated,
                    Critical,
                    "The claim advertises a black-box construction of key agreement from SNARKs and collision-resistant hash functions, but there is none, not even from a",
                )],
            ),
            (
                "There is a black-box separation between key agreement and one-way functions.",
                &[(
                    Known,
                    Info,
                    "Consistent with known results: there is no black-box construction of key agreement from one-way functions.",
                )],
            ),
            (
                "CDH does not imply DDH.",
                &[(
                    Open,
                    Suggestion,
                    "What is known is that there is no black-box proof of decisional Diffie-Hellman from computational Diffie-Hellman. The statement, as it reads here,",
                )],
            ),
            (
                "The DDH assumption implies the CDH assumption.",
                &[(
                    Known,
                    Info,
                    "Consistent with known results: decisional Diffie-Hellman already implies computational Diffie-Hellman.",
                )],
            ),
            (
                "There is no black-box construction of an IND-CCA2 secure public-key encryption scheme from an IND-CPA secure public-key encryption scheme.",
                &[(
                    Open,
                    Suggestion,
                    "The knowledge base has neither a black-box construction of CCA-secure public-key encryption from public-key encryption (IND-CPA) nor a result against",
                )],
            ),
            (
                "In the random oracle model, public-key encryption implies CCA-secure public-key encryption.",
                &[(
                    Known,
                    Info,
                    "Consistent with known results: public-key encryption (IND-CPA) and a random oracle together already yield CCA-secure public-key encryption.",
                )],
            ),
            (
                "Assuming indistinguishability obfuscation and one-way functions, there exists public-key encryption.",
                &[(
                    Known,
                    Info,
                    "Consistent with known results: indistinguishability obfuscation and one-way functions together already yield public-key encryption (IND-CPA).",
                )],
            ),
            (
                "Indistinguishability obfuscation and one-way functions do not imply public-key encryption.",
                &[(
                    Separated,
                    Warning,
                    "Known results say otherwise: indistinguishability obfuscation and one-way functions together yield public-key encryption (IND-CPA).",
                )],
            ),
            (
                "Assuming LWE, LPN, and SXDH, there exists an indistinguishability obfuscator.",
                &[(
                    Open,
                    Suggestion,
                    "The knowledge base neither derives nor refutes indistinguishability obfuscation from learning with errors, learning parity with noise and symmetric",
                )],
            ),
            (
                "Public-key encryption that is IND-CCA1 secure exists under DDH.",
                &[(
                    Known,
                    Info,
                    "Consistent with known results: decisional Diffie-Hellman already yields CCA-secure public-key encryption.",
                )],
            ),
            (
                "There are strongly unforgeable digital signatures if one-way functions exist.",
                &[(
                    Open,
                    Suggestion,
                    "Kurt knows digital signatures (EUF-CMA) from one-way functions, but has none on record that achieves SUF-CMA.",
                )],
            ),
            (
                "Lamport's one-time signature scheme is EUF-CMA secure assuming one-way functions.",
                &[(Known, Info, "Consistent with known results: one-way functions already yield one-time signatures.")],
            ),
            (
                "It is not known whether public-key encryption can be based on one-way functions.",
                &[(
                    Open,
                    Info,
                    "Open as far as Kurt knows, too. What is known is that there is no black-box construction of public-key encryption (IND-CPA) from one-way functions.",
                )],
            ),
            (
                "It remains open whether there is a black-box construction of key agreement from one-way functions.",
                &[(
                    Known,
                    Suggestion,
                    "Known results settle this: there is no black-box construction of key agreement from one-way functions.",
                )],
            ),
            (
                "It is not known whether one-way functions imply digital signatures.",
                &[(
                    Known,
                    Suggestion,
                    "Known results settle this: one-way functions yield digital signatures (EUF-CMA).",
                )],
            ),
            ("We conjecture that LWE implies witness encryption.", &[(Open, Info, "Open as far as Kurt knows, too.")]),
            (
                "It is not known whether IND-CPA security implies IND-CCA2 security.",
                &[(Known, Suggestion, "Known results settle this: IND-CPA does not imply IND-CCA2.")],
            ),
            (
                "It is an open question whether ElGamal is IND-CCA2 secure.",
                &[(Known, Suggestion, "Known results settle this: ElGamal encryption does not achieve IND-CCA2.")],
            ),
            (
                "It is unknown whether the Schnorr signature scheme is EUF-CMA secure in the standard model under the discrete logarithm assumption.",
                &[(
                    Open,
                    Info,
                    "Open as far as Kurt knows, too. What is known is that Schnorr identification and signatures are digital signatures (EUF-CMA) under discrete logarithm",
                )],
            ),
            (
                "ElGamal is not IND-CCA2 secure.",
                &[(Known, Info, "Consistent with known results: ElGamal encryption does not achieve IND-CCA2.")],
            ),
            (
                "The ElGamal encryption scheme is IND-CPA secure under the DDH assumption but not IND-CCA2 secure.",
                &[
                    (Known, Info, "Consistent with known results: ElGamal encryption does not achieve IND-CCA2."),
                    (
                        Known,
                        Info,
                        "Consistent with known results: ElGamal encryption is public-key encryption (IND-CPA), with a proof that reduces to decisional Diffie-Hellman in the",
                    ),
                ],
            ),
            (
                "Let E be the ElGamal encryption scheme. Then E is IND-CCA2 secure under DDH.",
                &[(Separated, Warning, "Known results say otherwise: ElGamal encryption does not achieve IND-CCA2.")],
            ),
            (
                "Hashed ElGamal is IND-CCA2 secure in the random oracle model under the gap Diffie-Hellman assumption.",
                &[(
                    Open,
                    Suggestion,
                    "ElGamal encryption does not achieve IND-CCA2. The statement may speak of a variant, or of a weaker notion.",
                )],
            ),
            (
                "The Fujisaki-Okamoto transform applied to ElGamal is IND-CCA2 secure in the random oracle model under CDH.",
                &[(
                    Known,
                    Info,
                    "Consistent with known results: the Fujisaki-Okamoto transform is CCA-secure public-key encryption in the random oracle model or the quantum random",
                )],
            ),
            (
                "Schnorr signatures are not strongly unforgeable.",
                &[(
                    Open,
                    Warning,
                    "Schnorr identification and signatures achieve SUF-CMA under discrete logarithm in the random oracle model. The statement would refute that.",
                )],
            ),
            (
                "The Boneh-Boyen signature scheme is strongly unforgeable.",
                &[(
                    Known,
                    Suggestion,
                    "Consistent with known results: Boneh-Boyen signatures achieve SUF-CMA under q-Strong Diffie-Hellman, which the statement leaves out.",
                )],
            ),
            (
                "The Boneh-Boyen signature scheme is strongly unforgeable under the CDH assumption.",
                &[(
                    Open,
                    Suggestion,
                    "Boneh-Boyen signatures achieve SUF-CMA under q-Strong Diffie-Hellman, which the statement's assumptions do not imply: a weaker assumption than the",
                )],
            ),
            (
                "PLONK is simulation-extractable.",
                &[(
                    Open,
                    Warning,
                    "The known proof that PLONK achieves simulation extractability lives in the algebraic group model or the random oracle model, which the statement does",
                )],
            ),
            (
                "STARKs are simulation-extractable in the random oracle model.",
                &[(
                    Open,
                    Suggestion,
                    "Kurt has nothing on record on whether STARK achieves simulation extractability: a new result, or one Kurt does not know yet.",
                )],
            ),
            (
                "Groth16 is a zero-knowledge SNARK in the algebraic group model under the q-DLOG assumption.",
                &[(
                    Known,
                    Info,
                    "Consistent with known results: Groth16 is a zkSNARK, with a proof that reduces to q-DLOG in the generic group model or the algebraic group model.",
                )],
            ),
            (
                "Groth16 is zero-knowledge and knowledge sound in the generic group model.",
                &[(Known, Info, "Consistent with known results: Groth16 is a zkSNARK in the generic group model.")],
            ),
            (
                "Groth16 is simulation-extractable in the algebraic group model under q-DLOG.",
                &[(
                    Separated,
                    Warning,
                    "Known results say otherwise: Groth16 does not achieve simulation extractability.",
                )],
            ),
            (
                "Regev's encryption scheme is IND-CPA secure if LWE is hard.",
                &[(
                    Known,
                    Info,
                    "Consistent with known results: Regev encryption is public-key encryption (IND-CPA), with a proof that reduces to learning with errors in the standard",
                )],
            ),
            (
                "Pedersen commitments are perfectly binding under the discrete logarithm assumption.",
                &[(
                    Separated,
                    Warning,
                    "Known results say otherwise: the Pedersen commitment is not a statistically binding commitment.",
                )],
            ),
            (
                "The Pedersen commitment is perfectly hiding and computationally binding under the discrete logarithm assumption.",
                &[(
                    Known,
                    Info,
                    "Consistent with known results: the Pedersen commitment is a statistically hiding commitment, with a proof that reduces to discrete logarithm in the",
                )],
            ),
            (
                "The Schnorr signature scheme is leakage-resilient under the discrete logarithm assumption in the random oracle model.",
                &[],
            ),
            (
                "Fully homomorphic encryption that is IND-CCA2 secure exists under LWE.",
                &[
                    (
                        Separated,
                        Warning,
                        "Known results say otherwise: fully homomorphic encryption does not achieve IND-CCA2.",
                    ),
                    (
                        Open,
                        Suggestion,
                        "The knowledge base neither derives nor refutes fully homomorphic encryption from learning with errors: a new implication, or one Kurt does not know",
                    ),
                ],
            ),
            (
                "EUF-CMA security implies SUF-CMA security.",
                &[(Separated, Warning, "Known results say otherwise: EUF-CMA does not imply SUF-CMA.")],
            ),
            (
                "IND-CPA security does not imply IND-CCA2 security.",
                &[(Known, Info, "Consistent with known results: IND-CPA does not imply IND-CCA2.")],
            ),
            (
                "There exists an IND-CPA secure public-key encryption scheme that is not IND-CCA2 secure.",
                &[(Known, Info, "Consistent with known results: IND-CPA does not imply IND-CCA2.")],
            ),
            (
                "Suppose there is a black-box construction of key agreement from one-way functions. Then P is not equal to NP.",
                &[],
            ),
            (
                "ElGamal encryption is not secure.",
                &[(
                    Known,
                    Suggestion,
                    "Consistent with known results in one sense: ElGamal encryption does not achieve NM-CPA. But ElGamal encryption is public-key encryption (IND-CPA)",
                )],
            ),
            (
                "The Schnorr signature scheme is not secure.",
                &[(
                    Open,
                    Warning,
                    "Schnorr identification and signatures are digital signatures (EUF-CMA) under discrete logarithm in the random oracle model. The statement would",
                )],
            ),
            (
                "Textbook RSA encryption is insecure.",
                &[(
                    Known,
                    Suggestion,
                    "Consistent with known results in one sense: textbook RSA does not achieve EUF-CMA or IND-CPA. But textbook RSA is a trapdoor permutation, so the",
                )],
            ),
            (
                "Under CDH, the DDH assumption holds.",
                &[(
                    Separated,
                    Warning,
                    "There is no black-box proof of decisional Diffie-Hellman from computational Diffie-Hellman; the proof must be non-black-box or use more than it",
                )],
            ),
            (
                "There is no generic reduction from CDH to DDH.",
                &[(
                    Known,
                    Info,
                    "Consistent with known results: there is no black-box proof of decisional Diffie-Hellman from computational Diffie-Hellman.",
                )],
            ),
        ];
        for (statement, expected) in expected {
            let found = check_claim(&kb, &extract_claim(&kb, "theorem-1", statement)).checks;
            assert_eq!(found.len(), expected.len(), "{statement}\n{found:#?}");
            for (c, (status, severity, note)) in found.iter().zip(*expected) {
                assert_eq!((c.status, c.severity), (*status, *severity), "{statement}\n{}", c.note);
                assert!(c.note.starts_with(note), "{statement}\n{}", c.note);
                assert!(c.proof.as_ref().is_none_or(|p| p.verified), "{statement}");
                // What is known comes with a proof.
                assert!(c.proof.is_some() || c.status == Open, "{statement}\n{}", c.note);
            }
        }
    }

    #[test]
    fn a_separation_is_not_advised_against_nor_improved_upon() {
        let kb = KnowledgeBase::load().unwrap();
        let claims = |statement: &str| vec![check_claim(&kb, &extract_claim(&kb, "theorem-1", statement))];
        let kinds = |statement: &str| -> Vec<String> {
            directions(&kb, &claims(statement), &[]).into_iter().map(|d| d.title).collect()
        };
        assert!(kinds("There is no black-box construction of key agreement from one-way functions.").is_empty());
        assert!(kinds("It is an open problem whether DDH implies indistinguishability obfuscation.").is_empty());
        // ElGamal encryption cannot be strengthened to what it is known to lack.
        let of_elgamal = kinds("The ElGamal encryption scheme is IND-CPA secure under the DDH assumption.");
        assert!(!of_elgamal.iter().any(|t| t.contains("IND-CCA2")), "{of_elgamal:?}");
        let of_a_scheme = kinds("The scheme is IND-CPA secure under the DDH assumption.");
        assert!(of_a_scheme.contains(&"Strengthen IND-CPA to IND-CCA2?".to_string()), "{of_a_scheme:?}");
        let advice =
            |text: &str| crate::analyze_snippet(&kb, text).advice.into_iter().map(|a| a.key).collect::<Vec<_>>();
        let claimed = advice("Assuming one-way functions, there is a black-box construction of key agreement.");
        assert!(claimed.contains(&"bb_conflict".to_string()), "{claimed:?}");
        let denied = advice("There is no black-box construction of key agreement from one-way functions.");
        assert!(!denied.iter().any(|k| k.starts_with("bb_")), "{denied:?}");
    }

    #[test]
    fn named_constructions_are_checked() {
        // As proven: DL in the random oracle model, with a certificate.
        let c = check(
            "In the random oracle model, the Schnorr signature scheme is EUF-CMA secure under the discrete logarithm assumption.",
        );
        let s = c.iter().find(|x| x.source == "schnorr").expect("a check of Schnorr");
        assert_eq!(s.status, CheckStatus::Known);
        assert!(s.proof.as_ref().is_some_and(|p| p.verified));

        // Without the model the known proof needs.
        let c = check("The Schnorr signature scheme is EUF-CMA secure under the discrete logarithm assumption.");
        let s = c.iter().find(|x| x.source == "schnorr").expect("a check of Schnorr");
        assert_eq!((s.status, s.severity), (CheckStatus::Open, Severity::Warning), "{}", s.note);

        // From less than the known proof uses: ElGamal needs DDH, not just DL.
        let c = check("The ElGamal encryption scheme is IND-CPA secure under the discrete logarithm assumption.");
        let s = c.iter().find(|x| x.source == "elgamal").expect("a check of ElGamal");
        assert_eq!((s.status, s.severity), (CheckStatus::Open, Severity::Suggestion), "{}", s.note);
        let c = check("The ElGamal encryption scheme is IND-CPA secure under the DDH assumption.");
        assert!(c.iter().any(|x| x.source == "elgamal" && x.status == CheckStatus::Known));

        // One of two known proofs is enough.
        let c = check("In the CRS model, Groth-Sahai proofs are NIZKs under the SXDH assumption.");
        let s = c.iter().find(|x| x.source == "groth_sahai").expect("a check of Groth-Sahai");
        assert_eq!(s.status, CheckStatus::Known, "{}", s.note);
        let c = check("In the CRS model, Groth-Sahai proofs are NIZKs under the DDH assumption.");
        let s = c.iter().find(|x| x.source == "groth_sahai").expect("a check of Groth-Sahai");
        assert_eq!((s.status, s.severity), (CheckStatus::Open, Severity::Suggestion), "{}", s.note);
        assert!(
            s.note.starts_with(
                "Groth-Sahai proofs are NIZKs for NP under symmetric external Diffie-Hellman or decision linear, which"
            ),
            "{}",
            s.note
        );
    }
}
