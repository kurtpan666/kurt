//! A close reading of the statements of a paper.
//!
//! For every definition, theorem and lemma: what it rests on, and how well
//! each of those is established in the paper; its proof sentence by sentence,
//! with what each sentence uses; where each assumption of the statement
//! enters; and notes for a careful reader. Nothing here is a judgement on
//! whether a proof is right. It shows where to look, and it says so when it
//! finds nothing.
//!
//! The questions are those of Lance Fortnow's proof-explainer: what exactly
//! is proved, what each step is for, and what a reader should not take on
//! trust. The answers here are read off the paper and the knowledge base
//! without a language model.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::LazyLock;

use kurt_kb::maps::noun;
use kurt_kb::reason::{Proof, decide};
use kurt_kb::{Kind, KnowledgeBase};
use kurt_kernel::Term;
use regex::Regex;
use serde::Serialize;

use crate::claims::{Claim, claim_sources};
use crate::games::{GameSketch, game_names};
use crate::segment::{Element, ElementKind, cross_refs};
use crate::{BibEntry, ElementReport};

/// How a statement is established in the paper, best first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Footing {
    /// A definition or a construction: nothing to prove.
    Defined,
    /// Proved in the paper.
    Proved,
    /// The proof is a pointer to the literature.
    Cited,
    /// Taken as an assumption or a conjecture.
    Assumed,
    /// Only a sketch or an idea of a proof is given.
    Sketched,
    /// Stated without a proof or a reference.
    Unproved,
}

#[derive(Clone, Debug, Serialize)]
pub struct Support {
    pub element: String,
    pub heading: String,
    pub footing: Footing,
    /// Named by the statement or its proof, not only through another one.
    pub direct: bool,
}

/// One sentence of a proof.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Step {
    pub text: String,
    /// The run-in heading before it ("Hiding.").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    /// What the sentence does in the proof, when its wording tells.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<&'static str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub refs: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cites: Vec<String>,
    /// Proof techniques named in it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub techniques: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub games: Vec<String>,
    /// The words that ask the reader to believe it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asserted: Option<String>,
    /// Starts a paragraph.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub paragraph: bool,
}

/// Where an assumption or a model of the statement enters the proof.
#[derive(Clone, Debug, Serialize)]
pub struct HypothesisPlace {
    pub concept: String,
    pub name: String,
    /// Indices into the steps.
    pub steps: Vec<usize>,
    /// Statements the proof uses that are about it.
    pub through: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Weight {
    /// Good to know.
    Info,
    /// Worth a second look.
    Look,
    /// Something is missing.
    Gap,
}

#[derive(Clone, Debug, Serialize)]
pub struct Note {
    /// The statement the note is about.
    pub element: String,
    pub kind: &'static str,
    pub weight: Weight,
    pub text: String,
    /// The words of the paper it is about.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quote: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<usize>,
    /// The derivation behind a remark from the knowledge base.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proof: Option<Box<Proof>>,
}

/// A result of the literature that proofs of the paper use.
#[derive(Clone, Debug, Serialize)]
pub struct Import {
    pub key: String,
    /// The entry of the bibliography.
    pub text: String,
    pub used_in: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Explanation {
    pub footing: Footing,
    /// One sentence on how the statement stands, its supports included.
    pub standing: String,
    /// Everything it rests on, in an order in which it can be read.
    pub rests_on: Vec<Support>,
    /// The statements that name it.
    pub used_by: Vec<String>,
    pub steps: Vec<Step>,
    pub hypotheses: Vec<HypothesisPlace>,
    /// Works cited by its proof or by the proofs it rests on.
    pub imports: Vec<String>,
    pub notes: Vec<Note>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Reading {
    pub statements: BTreeMap<String, Explanation>,
    /// The results no other statement builds on: what the paper is for.
    pub main: Vec<String>,
    /// How many statements stand on each footing (definitions left out).
    pub footing: BTreeMap<String, usize>,
    pub imports: Vec<Import>,
    /// Every note, the weightiest first.
    pub notes: Vec<Note>,
}

static ASSERTED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(?:it is (?:easy|straightforward|immediate|trivial|not (?:hard|difficult)) to (?:see|show|verify|check|prove)|(?:one|we) can easily (?:see|show|verify|check)|clearly|obviously|trivially|evidently|by (?:a )?(?:standard|routine|similar|analogous|straightforward|simple) (?:arguments?|calculations?|computations?|reductions?|hybrid arguments?)|(?:the )?(?:proof|details?|argument) (?:is|are) (?:omitted|left to the reader|standard|straightforward|similar|analogous|deferred)|we omit|left (?:to the reader|as an exercise)|(?:see|deferred to|in) the full version|well[- ]known that)\b",
    )
    .expect("valid regex")
});

/// Cues for what a sentence does, the more telling ones first.
static ROLES: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    [
        (r"(?i)\b(?:for (?:the sake of )?(?:a )?contradiction|towards? (?:a )?contradiction|suppose not)\b", "assumes the contrary"),
        (r"(?i)\b(?:a contradiction|contradicts|contradicting|which is impossible)\b", "reaches a contradiction"),
        (r"(?i)\bby induction\b|\binduction (?:on|hypothesis|step)\b", "induction"),
        (r"(?i)\b(?:without loss of generality|w\.?l\.?o\.?g\.?)(?:\W|$)", "narrows the case"),
        (r"(?i)\b(?:(?:two|three|four|several) cases|case \d|we distinguish|otherwise,)", "splits into cases"),
        (r"(?i)\b(?:it (?:suffices|is enough|remains) to|we (?:need|have|want|must) to (?:show|prove)|we (?:will )?(?:show|prove|claim) that)\b", "sets the goal"),
        (r"(?i)\btriangle inequality\b", "adds up the steps"),
        (r"(?i)\bunion bound\b", "adds up the bad events"),
        (r"(?i)\|\s*Pr\[.*\]\s*[-−–]\s*Pr\[.*(?:≤|<=|=)", "bounds a hop"),
        (r"(?i)\b(?:is |are )?(?:identically distributed|distributed (?:exactly|identically)|identical to|perfectly indistinguishable|same distribution)\b", "changes nothing"),
        (r"(?i)\b(?:we (?:construct|build|describe|define)|consider|let) (?:an? |the )?(?:adversary|algorithm|reduction|distinguisher|simulator|extractor)\b|\bthe (?:reduction|simulator|extractor|distinguisher)\b", "builds the reduction"),
        (r"(?i)\b(?:in game|game \d|game g|in hybrid|hybrid \d|hybrid h|is the real|we replace)\b", "changes the game"),
        (r"(?i)\bwith probability (?:at (?:most|least)|exactly|less|greater|negligible)|\bprobability (?:is )?at (?:most|least)\b", "bounds a probability"),
        (r"(?i)\bloses? (?:a |an )?(?:additional )?factor\b", "counts the loss"),
        (r"(?i)^(?:therefore|hence|thus|so|it follows|we conclude|this (?:completes|concludes|proves)|the (?:claim|theorem|lemma|result|statement) follows)\b|\b(?:completes|concludes) the proof\b", "concludes"),
    ]
    .into_iter()
    .map(|(r, role)| (Regex::new(r).expect("valid regex"), role))
    .collect()
});

/// A proof that builds one algorithm out of another: a reduction, a
/// simulator, an extractor. The name it is given, if any.
static BUILDS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\bwe (?:now |first )?(?:construct|build|describe|define|give|design|exhibit|present) (?:an? |the |our )?(?:(?:new|ppt|efficient|polynomial[- ]time|black[- ]box) )?(?:adversary|algorithm|reduction|distinguisher|simulator|extractor|inverter|solver|forger|attacker|predictor)(?:\s+(?-i:(?P<name>[A-Z][A-Za-z]?(?:'|_\{?[A-Za-z0-9]+\}?|[0-9])?))(?:[^\w']|$))?|\b(?:adversary|algorithm|reduction|distinguisher|simulator|extractor|inverter|solver|forger) (?-i:(?P<named>[A-Z][A-Za-z]?(?:'|_\{?[A-Za-z0-9]+\}?|[0-9])?)) (?:works|proceeds|operates|behaves) as follows",
    )
    .expect("valid regex")
});

/// Words that say how long an algorithm runs.
static TIMED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\brunning[- ]?times?\b|\bruns? in (?:(?:expected |strict(?:ly)? )?(?:polynomial|poly|linear|quadratic|quasi[- ]?polynomial|sub[- ]?exponential|constant) )?time\b|\bin (?:expected )?(?:polynomial )?time\b|\btime (?:complexity|bound|overhead)\b|\bpoly(?:nomial)?[- ]time\b|\bPPT\b|\bp\.p\.t\.|\befficient(?:ly)?\b|\bruntime\b|\b(?:same|similar|comparable) (?:running )?time\b|\boverhead\b|\btakes? (?:at most )?time\b|(?-i:\b[tT]|τ)(?:_\{?[A-Za-z0-9]+\}?|')\s*(?:≈|=|≤|<=|<)",
    )
    .expect("valid regex")
});

static ADV_NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"Adv(?:\[(?P<a>[A-Za-z][A-Za-z0-9-]*)\]|(?:_\{?[^()\s^{}]*\}?)?\^\{?(?P<b>[A-Za-z][A-Za-z0-9-]*)\}?)")
        .expect("valid regex")
});

static BRACKET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[([^\[\]\n]{1,120})\]").expect("valid regex"));

/// Words after which a full stop does not end a sentence.
pub(crate) const ABBREVIATIONS: [&str; 24] = [
    "e.g", "i.e", "cf", "vs", "eq", "eqs", "fig", "figs", "sec", "thm", "lem", "def", "prop", "cor", "resp", "w.r.t",
    "al", "a.k.a", "approx", "no", "ref", "refs", "etc", "st",
];

/// A proof shorter than this that cites something is a pointer to it.
const POINTER_WORDS: usize = 40;

/// Splits a proof into sentences, keeping formulas whole: brackets have to
/// be closed, and a new sentence does not start with a small letter.
pub fn sentences(text: &str) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    for (n, par) in text.split("\n\n").map(str::trim).filter(|p| !p.is_empty()).enumerate() {
        let chars: Vec<char> = par.chars().collect();
        let mut start = 0;
        let mut depth = 0i32;
        let mut first = n > 0;
        let mut push = |from: usize, to: usize, first: &mut bool| {
            let s: String = chars[from..to].iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
            if s.chars().any(char::is_alphanumeric) {
                out.push((s, std::mem::take(first)));
            }
        };
        for i in 0..chars.len() {
            match chars[i] {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth = (depth - 1).max(0),
                '.' | '!' | '?' => {
                    let next = chars.get(i + 1);
                    if next.is_some_and(|c| !c.is_whitespace()) || depth > 0 && i - start < 400 {
                        continue;
                    }
                    let word: String = {
                        let from = chars[start..i]
                            .iter()
                            .rposition(|c| c.is_whitespace() || *c == '(')
                            .map_or(start, |p| start + p + 1);
                        chars[from..i].iter().collect()
                    };
                    let initial = word.chars().count() == 1 && word.chars().all(char::is_uppercase) && chars[i] == '.';
                    let follows = chars[i + 1..].iter().find(|c| !c.is_whitespace());
                    if ABBREVIATIONS.contains(&word.to_lowercase().as_str())
                        || initial && follows.is_some_and(|c| c.is_uppercase()) && i - start < 30
                        || follows.is_some_and(|c| c.is_lowercase())
                    {
                        continue;
                    }
                    push(start, i + 1, &mut first);
                    start = i + 1;
                    depth = 0;
                }
                _ => {}
            }
        }
        push(start, chars.len(), &mut first);
    }
    out
}

fn words(s: &str) -> usize {
    s.split_whitespace().count()
}

/// "Hiding." or "Proof of soundness.": the name of a part, not a step.
fn is_heading(s: &str) -> bool {
    let name = s.trim_end_matches('.');
    let verb = |w: &str| matches!(w, "is" | "are" | "holds" | "follows" | "done" | "Contradiction" | "This" | "We");
    s.ends_with('.')
        && words(s) <= if name.starts_with("Proof ") { 6 } else { 3 }
        && s.chars().next().is_some_and(char::is_uppercase)
        && name.chars().all(|c| c.is_alphabetic() || matches!(c, ' ' | '-' | '\''))
        && !name.split_whitespace().any(verb)
}

fn footing(e: &Element) -> Option<Footing> {
    Some(match e.kind {
        ElementKind::Remark
        | ElementKind::Example
        | ElementKind::Figure
        | ElementKind::Table
        | ElementKind::Notation
        | ElementKind::Observation => return None,
        ElementKind::Assumption | ElementKind::Conjecture => Footing::Assumed,
        k if !k.is_provable() && k != ElementKind::Fact => Footing::Defined,
        _ => match &e.proof {
            Some(p) if p.sketch => Footing::Sketched,
            Some(p) if words(&p.text) < POINTER_WORDS && !keys_in(&p.text, &e.citations).is_empty() => Footing::Cited,
            Some(_) => Footing::Proved,
            None if !e.citations.is_empty() => Footing::Cited,
            None => Footing::Unproved,
        },
    })
}

/// The citation keys among `known` that occur in `text`.
fn keys_in(text: &str, known: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for c in BRACKET.captures_iter(text) {
        for k in c[1].split([',', ';']).map(str::trim) {
            if known.iter().any(|x| x == k) && !out.iter().any(|x| x == k) {
                out.push(k.to_string());
            }
        }
    }
    out
}

struct Reader<'a> {
    kb: &'a KnowledgeBase,
    elements: &'a [ElementReport],
    index: HashMap<&'a str, usize>,
    sketches: &'a [GameSketch],
}

impl Reader<'_> {
    fn element(&self, id: &str) -> Option<&Element> {
        self.index.get(id).map(|&i| &self.elements[i].element)
    }

    fn heading(&self, id: &str) -> String {
        self.index.get(id).map_or_else(|| id.to_string(), |&i| short(&self.elements[i].element))
    }

    /// The concepts a sentence is about: those it names, those named by an
    /// advantage such as Adv^prg_G(D), and the model a technique lives in.
    fn concepts(&self, text: &str) -> BTreeSet<String> {
        let mut out: BTreeSet<String> = self.kb.lexicon().find(text).1.into_iter().map(|m| m.concept).collect();
        let needs_oracle = |c: &String| {
            self.kb.concept(c).is_some_and(|c| c.kind == Kind::Technique && c.tags.iter().any(|t| t == "rom"))
        };
        if out.iter().any(needs_oracle) {
            out.insert("rom".into());
        }
        for c in ADV_NAME.captures_iter(text) {
            let name = c.name("a").or_else(|| c.name("b")).map_or("", |m| m.as_str()).to_uppercase();
            out.extend(self.kb.lexicon().find(&name).1.into_iter().map(|m| m.concept));
        }
        out
    }

    fn steps(&self, e: &Element) -> Vec<Step> {
        let Some(p) = &e.proof else { return Vec::new() };
        let text = p.text.trim_end_matches(['□', '■', '∎', ' ']);
        let mut part: Option<(String, bool)> = None;
        sentences(text)
            .into_iter()
            .filter_map(|(text, paragraph)| {
                if is_heading(&text) {
                    part = Some((text.trim_end_matches('.').to_string(), paragraph));
                    return None;
                }
                let (part, paragraph) = match part.take() {
                    Some((name, new)) => (Some(name), paragraph || new),
                    None => (None, paragraph),
                };
                let refs = cross_refs(&text)
                    .0
                    .into_iter()
                    .filter(|r| r != &e.id && self.index.contains_key(r.as_str()))
                    .collect();
                let techniques = self
                    .kb
                    .lexicon()
                    .find(&text)
                    .1
                    .into_iter()
                    .map(|m| m.concept)
                    .filter(|c| self.kb.concept(c).is_some_and(|c| c.kind == Kind::Technique))
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect();
                Some(Step {
                    part,
                    role: ROLES.iter().find(|(r, _)| r.is_match(&text)).map(|(_, role)| *role),
                    refs,
                    cites: keys_in(&text, &e.citations),
                    techniques,
                    games: game_names(&text),
                    asserted: ASSERTED.find(&text).map(|m| m.as_str().to_string()),
                    paragraph,
                    text,
                })
            })
            .collect()
    }

    /// What `id` rests on, dependencies before what uses them.
    fn rests_on(&self, id: &str) -> Vec<Support> {
        let mut order: Vec<String> = Vec::new();
        let mut seen: BTreeSet<String> = BTreeSet::from([id.to_string()]);
        // Depth first, children in the order of the paper.
        fn visit(r: &Reader<'_>, id: &str, seen: &mut BTreeSet<String>, order: &mut Vec<String>) {
            let Some(e) = r.element(id) else { return };
            let mut next: Vec<&String> = e.refs.iter().collect();
            next.sort_by_key(|x| r.index.get(x.as_str()));
            for x in next {
                if seen.insert(x.clone()) {
                    visit(r, x, seen, order);
                    order.push(x.clone());
                }
            }
        }
        visit(self, id, &mut seen, &mut order);
        let direct = self.element(id).map(|e| e.refs.clone()).unwrap_or_default();
        order
            .into_iter()
            .filter_map(|x| {
                let footing = footing(self.element(&x)?)?;
                Some(Support { heading: self.heading(&x), footing, direct: direct.contains(&x), element: x })
            })
            .collect()
    }

    fn hypotheses(&self, e: &Element, claim: &Claim, steps: &[Step]) -> Vec<HypothesisPlace> {
        let about: Vec<BTreeSet<String>> = steps.iter().map(|s| self.concepts(&s.text)).collect();
        let oracle = ["rom", "qrom", "random_oracle"];
        claim
            .assumptions
            .iter()
            .chain(&claim.models)
            .map(|c| {
                let same = |x: &String| {
                    x == c
                        || oracle.contains(&c.as_str()) && oracle.contains(&x.as_str())
                        || self.kb.holds(&Term::app("equivalent", vec![Term::sym(c), Term::sym(x)]))
                };
                let places = about.iter().enumerate().filter(|(_, a)| a.iter().any(same)).map(|(i, _)| i).collect();
                let through = e
                    .refs
                    .iter()
                    .filter(|r| self.element(r).is_some_and(|x| self.concepts(&x.statement).iter().any(same)))
                    .cloned()
                    .collect();
                let name = self.kb.display(&Term::sym(c));
                HypothesisPlace { concept: c.clone(), name, steps: places, through }
            })
            .collect()
    }

    /// Assumptions known results do without: for some proper subset of the
    /// assumptions, everything the claim achieves already follows.
    fn spare_assumptions(&self, claim: &Claim) -> Vec<(String, Option<Proof>)> {
        if claim.assumptions.len() < 2 || claim.achieves.is_empty() || claim.negative || claim.open {
            return Vec::new();
        }
        let base = self.kb.base();
        let mut out = Vec::new();
        for a in &claim.assumptions {
            let rest: Vec<String> = claim.given(self.kb).into_iter().filter(|x| x != a).collect();
            // A result that one of the others implies is no additional demand.
            let proof = claim_sources(self.kb, &rest).into_iter().find_map(|z| {
                let atoms: Vec<Term> =
                    claim.achieves.iter().map(|p| Term::app("implies", vec![Term::sym(&z), Term::sym(p)])).collect();
                atoms.iter().all(|t| base.holds(t)).then(|| decide(self.kb, base, &atoms[0]).proof)
            });
            if let Some(p) = proof {
                out.push((a.clone(), p));
            }
        }
        out
    }

    fn notes(
        &self,
        r: &ElementReport,
        footing: Footing,
        steps: &[Step],
        hyps: &[HypothesisPlace],
        rests: &[Support],
    ) -> Vec<Note> {
        let e = &r.element;
        let mut out: Vec<Note> = Vec::new();
        let mut note = |kind, weight, text: String, quote: Option<String>, step| {
            out.push(Note { element: e.id.clone(), kind, weight, text, quote, step, proof: None });
        };
        match footing {
            Footing::Unproved => {
                note("no_proof", Weight::Gap, "Stated without a proof or a reference.".into(), None, None)
            }
            Footing::Sketched => note("sketch", Weight::Gap, "Only a sketch of the proof is given.".into(), None, None),
            Footing::Cited => {
                let keys = e.proof.as_ref().map_or_else(|| e.citations.clone(), |p| keys_in(&p.text, &e.citations));
                note("pointer", Weight::Info, format!("The proof is taken from {}.", bracketed(&keys)), None, None);
            }
            _ => {}
        }
        for (i, s) in steps.iter().enumerate() {
            if let Some(words) = &s.asserted {
                let text = if s.cites.is_empty() && s.refs.is_empty() {
                    format!("“{words}”: asserted, not argued.")
                } else {
                    format!("“{words}”: see whether what is cited covers it.")
                };
                note("asserted", Weight::Look, text, Some(s.text.clone()), Some(i));
            }
        }
        let long_enough = e.proof.as_ref().is_some_and(|p| !p.sketch && words(&p.text) >= POINTER_WORDS);
        // A reduction that is right but slow proves nothing: how long it runs
        // has to be shown too, and it enters every concrete bound.
        let built = steps.iter().enumerate().find_map(|(i, s)| BUILDS.captures(&s.text).map(|c| (i, c)));
        if let (Some((i, c)), true) = (built, long_enough) {
            let timed = e.proof.as_ref().is_some_and(|p| TIMED.is_match(&p.text));
            if !timed {
                let name = c.name("name").or_else(|| c.name("named")).map(|m| m.as_str());
                let what = name.map_or_else(|| "a reduction".to_string(), |n| n.to_string());
                note(
                    "running_time",
                    Weight::Look,
                    format!(
                        "The proof builds {what} but never says how long it runs: a reduction must run in polynomial \
                         time, and its running time enters any concrete bound."
                    ),
                    Some(steps[i].text.clone()),
                    Some(i),
                );
            }
        }
        for h in hyps.iter().filter(|h| long_enough && h.steps.is_empty() && h.through.is_empty()) {
            note(
                "unused",
                Weight::Look,
                format!("The proof does not name {}: find the step that needs it.", h.name),
                None,
                None,
            );
        }
        if let Some(sk) = self.sketches.iter().find(|s| s.element == e.id) {
            if sk.hops_read < sk.hops {
                note(
                    "hops",
                    Weight::Look,
                    match (sk.hops - sk.hops_read, sk.hops) {
                        (_, 1) => "The hop of the proof states no bound that Kurt can read.".into(),
                        (2, 2) => "Neither of the 2 hops of the proof states a bound that Kurt can read.".into(),
                        (k, n) if k == n => {
                            format!("None of the {n} hops of the proof states a bound that Kurt can read.")
                        }
                        (1, n) => format!("One of the {n} hops of the proof states no bound that Kurt can read."),
                        (k, n) => format!("{k} of the {n} hops of the proof state no bound that Kurt can read."),
                    },
                    None,
                    None,
                );
            }
            if let Some(c) = &sk.check
                && c.claim_holds == Some(false)
            {
                let short = c.residual.as_deref().map(|x| format!(", short of {x}")).unwrap_or_default();
                note(
                    "bound",
                    Weight::Gap,
                    format!("The hops add up to {}, which the stated bound does not cover{short}.", c.derived),
                    None,
                    None,
                );
            }
        }
        // Results the proof itself uses, as opposed to those the statement names.
        let here = self.index.get(e.id.as_str()).copied();
        let used: BTreeSet<&String> = steps.iter().flat_map(|s| s.refs.iter()).collect();
        for x in &used {
            let Some(other) = self.element(x).filter(|o| o.kind.is_provable()) else { continue };
            let mutual = other.proof.as_ref().is_some_and(|p| cross_refs(&p.text).0.contains(&e.id));
            if mutual {
                note(
                    "circular",
                    Weight::Gap,
                    format!(
                        "This proof refers to {0}, and the proof of {0} refers back: check that neither uses the other.",
                        self.heading(x)
                    ),
                    None,
                    None,
                );
            } else if self.index.get(x.as_str()).copied() > here {
                note(
                    "forward",
                    Weight::Info,
                    format!("Uses {}, which comes later in the paper.", self.heading(x)),
                    None,
                    None,
                );
            }
        }
        let weak = |f: Footing| rests.iter().filter(|s| s.footing == f).map(|s| s.heading.clone()).collect::<Vec<_>>();
        if footing != Footing::Unproved {
            for (f, how) in [(Footing::Unproved, "stated without a proof"), (Footing::Sketched, "only sketched")] {
                let names = weak(f);
                if !names.is_empty() {
                    let verb = if names.len() == 1 { "is" } else { "are" };
                    note(
                        "weak_support",
                        Weight::Look,
                        format!("Rests on {}, which {verb} {how}.", listed(&names)),
                        None,
                        None,
                    );
                }
            }
        }
        if let Some(claim) = &r.claim {
            let name = |id: &String| noun(self.kb, &Term::sym(id)).0;
            let achieved = listed(&claim.achieves.iter().map(name).collect::<Vec<_>>());
            for (a, proof) in self.spare_assumptions(claim) {
                let rest: Vec<String> = claim.assumptions.iter().filter(|x| **x != a).map(name).collect();
                out.push(Note {
                    element: e.id.clone(),
                    kind: "spare",
                    weight: Weight::Look,
                    text: format!(
                        "Known results give {achieved} from {} alone. What is the use of {} here?",
                        listed(&rest),
                        name(&a)
                    ),
                    quote: None,
                    step: None,
                    proof: proof.map(Box::new),
                });
            }
        }
        out
    }

    fn explain(&self, r: &ElementReport) -> Option<Explanation> {
        let e = &r.element;
        let footing = footing(e)?;
        let steps = self.steps(e);
        let rests_on = self.rests_on(&e.id);
        let hypotheses = r.claim.as_ref().map(|c| self.hypotheses(e, c, &steps)).unwrap_or_default();
        let notes = self.notes(r, footing, &steps, &hypotheses, &rests_on);
        let used_by =
            self.elements.iter().filter(|x| x.element.refs.contains(&e.id)).map(|x| x.element.id.clone()).collect();
        let mut imports: Vec<String> = Vec::new();
        for x in std::iter::once(e.id.as_str()).chain(rests_on.iter().map(|s| s.element.as_str())) {
            for k in self.element(x).map(imported).unwrap_or_default() {
                if !imports.contains(&k) {
                    imports.push(k);
                }
            }
        }
        Some(Explanation {
            standing: standing(e, footing, &rests_on, &imports),
            footing,
            rests_on,
            used_by,
            steps,
            hypotheses,
            imports,
            notes,
        })
    }
}

/// The works a statement takes something from: those its proof cites or, when
/// it has no proof, those the statement is attributed to.
fn imported(e: &Element) -> Vec<String> {
    match &e.proof {
        Some(p) => keys_in(&p.text, &e.citations),
        None if e.kind.is_provable() => e.citations.clone(),
        None => Vec::new(),
    }
}

fn short(e: &Element) -> String {
    format!("{} {}", e.kind.label(), e.number).trim().to_string()
}

fn bracketed(keys: &[String]) -> String {
    listed(&keys.iter().map(|k| format!("[{k}]")).collect::<Vec<_>>())
}

/// "a", "a and b", "a, b and c".
fn listed(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [a] => a.clone(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    }
}

fn standing(e: &Element, footing: Footing, rests: &[Support], imports: &[String]) -> String {
    let own = imported(e);
    let mut text: String = match footing {
        Footing::Defined => return String::new(),
        Footing::Assumed => return format!("The paper takes this {} as given.", e.kind.as_str()),
        Footing::Unproved => return "Stated without a proof or a reference.".into(),
        Footing::Cited => return format!("The proof is taken from {}.", bracketed(&own)),
        Footing::Sketched => "The proof is only a sketch".into(),
        Footing::Proved => "Proved here".into(),
    };
    let on = |f: Footing, how: &str| {
        rests.iter().filter(move |s| s.footing == f).map(|s| format!("{}{how}", s.heading)).collect::<Vec<_>>()
    };
    let weak = [on(Footing::Unproved, " (not proved)"), on(Footing::Sketched, " (only sketched)")].concat();
    let given = on(Footing::Assumed, "");
    if !weak.is_empty() {
        let link = if footing == Footing::Proved { ", but it rests on" } else { ", and it rests on" };
        text += &format!("{link} {}", listed(&weak));
    } else if !given.is_empty() {
        text += &format!(" from {}", listed(&given));
    }
    if !imports.is_empty() {
        text += &format!("; results taken from {}", bracketed(imports));
    } else if footing == Footing::Proved && weak.is_empty() && given.is_empty() && !rests.is_empty() {
        text += ", from the definitions up";
    }
    text + "."
}

/// Reads every statement of a paper closely.
pub fn read(
    kb: &KnowledgeBase,
    elements: &[ElementReport],
    sketches: &[GameSketch],
    bibliography: &[BibEntry],
) -> Reading {
    let index = elements.iter().enumerate().map(|(i, e)| (e.element.id.as_str(), i)).collect();
    let reader = Reader { kb, elements, index, sketches };
    let mut out = Reading::default();
    for r in elements {
        let Some(x) = reader.explain(r) else { continue };
        if x.footing != Footing::Defined {
            let name = serde_json::to_value(x.footing).ok().and_then(|v| v.as_str().map(str::to_string));
            *out.footing.entry(name.unwrap_or_default()).or_default() += 1;
        }
        let builds = |id: &String| reader.element(id).is_some_and(|o| o.kind.is_provable());
        if r.element.kind.is_provable() && !x.used_by.iter().any(builds) {
            out.main.push(r.element.id.clone());
        }
        for key in imported(&r.element) {
            match out.imports.iter_mut().find(|i| i.key == key) {
                Some(i) => i.used_in.push(r.element.id.clone()),
                None => out.imports.push(Import {
                    text: bibliography.iter().find(|b| b.key == key).map(|b| b.text.clone()).unwrap_or_default(),
                    used_in: vec![r.element.id.clone()],
                    key,
                }),
            }
        }
        out.notes.extend(x.notes.iter().cloned());
        out.statements.insert(r.element.id.clone(), x);
    }
    // Results stay before the lemmas made for them, theorems before the rest.
    out.main.sort_by_key(|id| reader.element(id).is_none_or(|e| e.kind != ElementKind::Theorem));
    out.notes.sort_by_key(|n| std::cmp::Reverse(n.weight));
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::{ExtractedText, analyze};

    fn split(s: &str) -> Vec<String> {
        sentences(s).into_iter().map(|x| x.0).collect()
    }

    #[test]
    fn sentences_keep_formulas_and_abbreviations_whole() {
        assert_eq!(
            split(
                "By Eq. (3), i.e. the bound of Naor et al. [Nao91], we are done. Pr[A(x. y) = 1] is small. So is Pr[B]!"
            ),
            [
                "By Eq. (3), i.e. the bound of Naor et al. [Nao91], we are done.",
                "Pr[A(x. y) = 1] is small.",
                "So is Pr[B]!"
            ]
        );
        assert_eq!(split("See J. Kilian. The rest is clear."), ["See J. Kilian.", "The rest is clear."]);
        assert_eq!(split("A bound of 0.5 holds. "), ["A bound of 0.5 holds."]);
        let two = sentences("Binding. One.\n\nHiding. Two.");
        assert_eq!(two.iter().map(|x| x.1).collect::<Vec<_>>(), [false, false, true, false]);
        assert!(is_heading("Hiding.") && is_heading("Proof of soundness."));
        assert!(!is_heading("The claim follows.") && !is_heading("So we are done.") && !is_heading("c = u."));
    }

    fn read_text(body: &str) -> Reading {
        let kb = KnowledgeBase::load().unwrap();
        let page = format!("A Paper\nAda Example\n\nAbstract. Short.\n\n1 Introduction\n\n{body}");
        let text = ExtractedText::from_pages(vec![page], "test");
        analyze(&kb, &text, "t").reading
    }

    #[test]
    fn what_a_theorem_rests_on() {
        let r = read_text(
            "Definition 1. A function is one-way if it is hard to invert.\n\nLemma 2. If one-way functions exist then pseudorandom generators exist.\n\nProof. By [HILL99] and Definition 1. □\n\nLemma 3. Every scheme has a key.\n\nTheorem 4. Assuming one-way functions exist, commitments exist.\n\nProof. Clearly the generator of Lemma 2 is enough. Let A be an adversary that breaks the scheme with probability p. We construct a reduction that runs A on a key given by Lemma 3 and forwards its answer to the challenger of the one-way function, so that it inverts whenever A succeeds. This completes the proof. □\n\nReferences\n[HILL99] J. Hastad et al. A pseudorandom generator from any one-way function.\n",
        );
        assert_eq!(r.main, ["theorem-4"]);
        let t = &r.statements["theorem-4"];
        assert_eq!(t.footing, Footing::Proved);
        let seen: Vec<(&str, Footing, bool)> =
            t.rests_on.iter().map(|s| (s.element.as_str(), s.footing, s.direct)).collect();
        assert_eq!(
            seen,
            [
                ("definition-1", Footing::Defined, false),
                ("lemma-2", Footing::Cited, true),
                ("lemma-3", Footing::Unproved, true)
            ]
        );
        assert_eq!(t.standing, "Proved here, but it rests on Lemma 3 (not proved); results taken from [HILL99].");
        assert_eq!(t.imports, ["HILL99"]);
        assert_eq!(r.imports.len(), 1);
        assert!(r.imports[0].text.contains("pseudorandom generator") && r.imports[0].used_in == ["lemma-2"]);

        // The proof, sentence by sentence.
        assert_eq!(t.steps.len(), 4);
        assert_eq!(t.steps[0].asserted.as_deref(), Some("Clearly"));
        assert_eq!(t.steps[0].refs, ["lemma-2"]);
        assert_eq!(t.steps[2].role, Some("builds the reduction"));
        assert_eq!(t.steps[3].role, Some("concludes"));
        // The assumption enters where the one-way function is attacked, and through Lemma 2.
        assert_eq!(t.hypotheses.len(), 1);
        assert_eq!((t.hypotheses[0].concept.as_str(), t.hypotheses[0].steps.as_slice()), ("owf", &[2usize][..]));
        assert_eq!(t.hypotheses[0].through, ["lemma-2"]);

        let kinds: Vec<&str> = t.notes.iter().map(|n| n.kind).collect();
        assert_eq!(kinds, ["asserted", "running_time", "weak_support"]);
        let slow = &t.notes[1];
        assert_eq!(slow.step, Some(2));
        assert!(slow.text.starts_with("The proof builds a reduction but never says how long it runs"), "{}", slow.text);
        assert_eq!(r.statements["lemma-3"].notes[0].kind, "no_proof");
        assert_eq!(r.footing, BTreeMap::from([("cited".into(), 1), ("proved".into(), 1), ("unproved".into(), 1)]));
        assert_eq!(r.notes[0].weight, Weight::Gap);
        assert_eq!(r.statements["lemma-2"].used_by, ["theorem-4"]);
    }

    #[test]
    fn circles_and_things_never_used() {
        let long = "The simulator runs the adversary, answers its queries at random, keeps a table of the answers, and outputs whatever the adversary outputs at the end; the two views differ only when a query repeats, which the table prevents by construction of the simulator and of its answers.";
        let r = read_text(&format!(
            "Lemma 1. Assuming collision-resistant hash functions, the scheme is a commitment scheme.\n\nProof. {long} By Theorem 2 we are done. □\n\nTheorem 2. The scheme is hiding.\n\nProof. {long} The rest follows from Lemma 1. □\n"
        ));
        let kinds = |id: &str| r.statements[id].notes.iter().map(|n| n.kind).collect::<Vec<_>>();
        assert!(kinds("lemma-1").contains(&"circular") && kinds("theorem-2").contains(&"circular"));
        let unused = r.statements["lemma-1"].notes.iter().find(|n| n.kind == "unused").unwrap();
        assert!(unused.text.to_lowercase().contains("collision"), "{}", unused.text);
    }

    #[test]
    fn a_reduction_says_how_long_it_runs() {
        let body = "Let A be an adversary against the scheme that wins with advantage ε. {build} It gives A the public key g^x and the challenge (g^y, Z), answers its queries with the secret it chose itself, and outputs 1 exactly when A guesses the hidden bit. When Z = g^{xy} the view of A is that of the real game, and otherwise it is independent of the bit. {time} Hence B distinguishes with advantage ε, and the theorem follows.";
        let proofs = [
            ("We construct an adversary B against the DDH assumption.", "", Some("B")),
            ("Adversary B' works as follows.", "", Some("B'")),
            ("We now build a distinguisher D_1 for the two games.", "", Some("D_1")),
            (
                "We construct an adversary B against the DDH assumption.",
                "B runs in polynomial time, since A does.",
                None,
            ),
            ("We construct an adversary B against the DDH assumption.", "Clearly B is efficient.", None),
            (
                "We construct an adversary B against the DDH assumption.",
                "Its running time is that of A plus q exponentiations.",
                None,
            ),
            ("We construct an adversary B against the DDH assumption.", "Then t' ≤ t + q·t_exp.", None),
            ("Consider the following game.", "", None),
        ];
        for (build, time, expected) in proofs {
            let text = body.replace("{build}", build).replace("{time}", time);
            let r = read_text(&format!(
                "Theorem 1. If the DDH assumption holds, then the scheme is IND-CPA secure.\n\nProof. {text} □\n"
            ));
            let slow: Vec<&Note> =
                r.statements["theorem-1"].notes.iter().filter(|n| n.kind == "running_time").collect();
            match expected {
                Some(name) => {
                    assert_eq!(slow.len(), 1, "{build} {time}");
                    assert!(slow[0].text.starts_with(&format!("The proof builds {name} but")), "{}", slow[0].text);
                    assert_eq!(slow[0].quote.as_deref().map(|q| q.starts_with(&build[..10])), Some(true));
                }
                None => assert!(slow.is_empty(), "{build} {time}: {:?}", slow[0].text),
            }
        }
        // A proof too short to say much is a pointer, and not held to it.
        let r = read_text(
            "Theorem 1. If the DDH assumption holds, then the scheme is IND-CPA secure.\n\nProof. We construct an adversary B against DDH from A. □\n",
        );
        assert!(r.statements["theorem-1"].notes.iter().all(|n| n.kind != "running_time"));
    }

    #[test]
    fn an_assumption_known_results_do_without() {
        let r = read_text(
            "Theorem 1. Assuming one-way functions and the LWE assumption, there is a pseudorandom generator.\n\nProof. Combine them. □\n",
        );
        let spare: Vec<&Note> = r.statements["theorem-1"].notes.iter().filter(|n| n.kind == "spare").collect();
        // Either assumption alone gives generators.
        assert_eq!(spare.len(), 2, "{:?}", r.statements["theorem-1"].notes);
        assert!(spare.iter().all(|n| n.proof.as_ref().is_some_and(|p| p.verified)));
    }
}
