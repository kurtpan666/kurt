//! From text to structured claims.
//!
//! A theorem statement is split into a premise ("Assuming ...", "If ...,
//! then", "Let ... be ...", "... under the ... assumption", "One-way functions
//! imply ...") and a conclusion. Concepts recognised in the premise that are
//! assumptions or primitives become the claim's assumptions; primitives,
//! notions and constructions in the conclusion are what it achieves. "If an
//! adversary breaks X, then there is one that breaks Y" says that Y gives X. A
//! statement can also say what cannot be, "There is no black-box construction
//! of ...", "... is not IND-CCA2 secure", or that nobody knows. The extraction
//! is heuristic and every claim records the text it came from, so a reader can
//! correct it before Kurt reasons about it.

use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::LazyLock;

use kurt_kb::maps::{name_within, sentence};
use kurt_kb::{Kind, KnowledgeBase, Mention};
use kurt_kernel::Term;
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::critique::atom;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Claim {
    /// Element the claim was extracted from (e.g. `theorem-3`).
    pub element: String,
    pub assumptions: Vec<String>,
    pub achieves: Vec<String>,
    pub notions: Vec<String>,
    /// What the statement says is not met: "IND-CPA but not IND-CCA2 secure".
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub denied: Vec<String>,
    pub models: Vec<String>,
    /// Named constructions the statement is about.
    pub subjects: Vec<String>,
    /// Named constructions the statement builds on.
    pub uses: Vec<String>,
    /// `Some(true)` for an advertised black-box construction,
    /// `Some(false)` for an explicitly non-black-box one.
    pub black_box: Option<bool>,
    /// The statement says that there is no such thing: "There is no black-box
    /// construction of key agreement from one-way functions."
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub negative: bool,
    /// The statement says that nobody knows: "It is an open problem whether".
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub open: bool,
    pub qualifiers: Vec<String>,
    pub premise: String,
    pub conclusion: String,
    /// No word of the statement was passed over that could change what it
    /// says, such as "hashed" or "one-time".
    #[serde(skip)]
    pub plain: bool,
    /// It speaks of the security of the constructions as such: "is secure",
    /// "an adversary that breaks the scheme".
    #[serde(skip)]
    pub outright: bool,
}

/// A piece of a claim as it was read: a concept, a sign between two, or a tag
/// on the whole, such as the model.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Piece {
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub tag: bool,
}

impl Claim {
    /// The claim as it was read, to be shown: "decisional Diffie-Hellman ⇒
    /// ElGamal encryption : IND-CPA , not IND-CCA2", and the tags. Empty where
    /// nothing was recognised.
    pub fn reading(&self, kb: &KnowledgeBase) -> Vec<Piece> {
        let piece = |text: &str, tag| Piece { text: text.into(), id: None, tag };
        let sign = |text| piece(text, false);
        let named = |id: &String, tag| Piece { text: name_within(kb, &Term::sym(id)), id: Some(id.clone()), tag };
        let listed = |ids: &[String], between: &'static str| -> Vec<Piece> {
            let mut out = Vec::new();
            for id in ids {
                if !out.is_empty() {
                    out.push(sign(between));
                }
                out.push(named(id, false));
            }
            out
        };
        // A notion that goes with the primitive needs no mention.
        let with_it = |n: &String| self.achieves.iter().any(|p| kb.holds(&atom("has_notion", &[p, n])));
        let notions = self.notions.iter().filter(|n| !with_it(n));
        let gives: Vec<String> = self.achieves.iter().chain(notions).cloned().collect();
        let from = [&self.assumptions[..], &self.uses].concat();
        let nothing_said = gives.is_empty() && self.denied.is_empty();
        if from.is_empty() && nothing_said && self.subjects.is_empty() {
            return Vec::new();
        }

        let mut out = listed(&from, "+");
        let apart = from.is_empty() && self.negative && self.subjects.is_empty() && self.black_box == Some(true);
        if apart && gives.len() == 2 {
            out.extend([named(&gives[0], false), sign("⇎"), named(&gives[1], false)]);
        } else {
            if !from.is_empty() {
                out.push(sign(if self.negative { "⇏" } else { "⇒" }));
            }
            out.extend(listed(&self.subjects, ","));
            let of_them = !self.subjects.is_empty() && (!nothing_said || self.outright);
            if of_them {
                out.push(sign(":"));
            }
            if from.is_empty() && self.negative {
                out.push(sign(if of_them { "not" } else { "no" }));
            }
            out.extend(listed(&gives, ","));
            for (i, id) in self.denied.iter().enumerate() {
                if i > 0 || !gives.is_empty() {
                    out.push(sign(","));
                }
                out.extend([sign("not"), named(id, false)]);
            }
            if nothing_said {
                match (of_them, self.subjects.is_empty()) {
                    (true, _) => out.push(sign("secure")),
                    (false, true) => out.push(sign("…")),
                    (false, false) => {}
                }
            }
        }
        match self.black_box {
            Some(true) => out.push(piece("black-box", true)),
            Some(false) => out.push(piece("non-black-box", true)),
            None => {}
        }
        out.extend(self.models.iter().map(|m| named(m, true)));
        if self.open {
            out.push(piece("said to be open", true));
        }
        if let Some(first) = out.first_mut() {
            first.text = sentence(&first.text);
        }
        out
    }

    pub fn is_empty(&self) -> bool {
        self.assumptions.is_empty() && self.achieves.is_empty() && self.notions.is_empty() && self.denied.is_empty()
    }

    /// All that constructions may start from: what is assumed, and the oracle
    /// of the model.
    pub(crate) fn given(&self, kb: &KnowledgeBase) -> Vec<String> {
        let notion = |x: &String| kb.concept(x).is_some_and(|c| c.kind == Kind::Notion);
        let mut out: Vec<String> = self.assumptions.iter().filter(|x| !notion(x)).cloned().collect();
        if self.models.iter().any(|m| ["rom", "qrom", "random_oracle"].contains(&m.as_str())) {
            push(&mut out, "random_oracle");
        }
        out
    }
}

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("valid regex")
}

/// "If X, then", within a sentence.
static IF_THEN: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?is)^\s*(?:(?:and|moreover|furthermore|now),?\s+)?(?:if|assuming|assume|suppose|under|let|given)\b.*?\bthen\b,?",
    )
});

/// "Assuming X,", "In the random oracle model,".
static IF_COMMA: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?is)^\s*(?:(?:and|moreover|furthermore|now),?\s+)?(?:if|unless|assuming|under|given|provided|in the)\b[^,]{3,240},",
    )
});

/// A sentence of its own: "Let G be a group."
static LET: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)^\s*(?:let|suppose|assume|fix|consider|denote)\b"));

static THEN: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)^\s*then\b,?"));

static ASSUMPTION_CUE: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?i)\b(?:assuming|under|based on|from|if|unless|relies on|hardness of|reduces? to|secure under|secure assuming|provided|given)\b",
    )
});

/// "X implies Y", "X does not suffice for Y".
static IMPLIES: LazyLock<Regex> = LazyLock::new(|| {
    regex(concat!(
        r"(?i)\b(?:(?:does|do|did|can|could|may|might|will|would)(?:\s?not|n't)?\s+|(?:can't|also|already|trivially|in turn|directly|together|always|even)\s+)*",
        r"(?:impl(?:y|ies)|yields?|entails?|gives?|suffices?\s+(?:for|to)|(?:is|are)\s+(?:strictly\s+)?stronger\s+than|",
        r"(?:is|are)\s+(?:not\s+)?(?:sufficient|enough|insufficient)\s+(?:for|to))\b",
    ))
});

/// "There is an oracle relative to which X exists but Y does not."
static RELATIVE: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?is)\brelative to (?:which|it)\b(?P<p>.*?)\b(?:but|yet|while|whereas|and)\b(?P<c>.*(?:\bno\b|\bnot\b|n't\b).*)$",
    )
});

/// "an adversary that breaks": what a statement of security speaks of.
static ATTACK: LazyLock<Regex> = LazyLock::new(|| {
    regex(concat!(
        r"(?i)\b(?:(?:adversar(?:y|ies)|attackers?|forgers?|distinguishers?|algorithms?|machines?)\b[^.;]{0,160}?\b",
        r"(?:against|breaks?|breaking|attacks|attacking|violates?|wins|winning|forges?|distinguish(?:es|ing)?|solves?|solving|computes?|inverts?)",
        r"|(?:distinguishers?|forgers?)\s+(?:for|of))\b",
    ))
});

/// "there is another one that breaks", "X is easy": what an attack gives.
static GIVES_ATTACK: LazyLock<Regex> = LazyLock::new(|| {
    regex(concat!(
        r"(?i)\b(?:(?:there\s+(?:also\s+)?(?:is|are|exists?|must\s+be)|(?:we|one)\s+can\s+(?:construct|build|obtain|use|turn)|",
        r"we\s+(?:construct|build|obtain)|can\s+be\s+(?:used|turned|transformed|converted))\b[^.;]{0,120}?\b",
        r"(?:adversar(?:y|ies)|attackers?|solvers?|algorithms?|distinguishers?|forgers?|inverters?|reductions?|one|B)|",
        r"X+\s+(?:(?:problem|assumption)s?\s+)?(?:(?:is|are)\s+(?:easy|broken|solvable|not\s+hard)|can\s+be\s+(?:solved|broken)))\b",
    ))
});

/// What is said of an assumption that follows: "then DDH holds".
static HOLDS: LazyLock<Regex> = LazyLock::new(|| {
    regex(r"(?i)^\s*(?:(?:assumption|problem)s?\s+)?(?:also\s+)?(?:holds?|(?:is|are|remains?)\s+(?:also\s+)?hard)\b")
});

/// "a reduction from CDH to DDH", before the cue: solving the one is reduced to
/// solving the other, and so the hardness of the other follows.
static REDUCTION: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)\breductions?\s*$"));

/// Says that something cannot be, of a text in which `X` stands for what is
/// constructed. What stands in `of` narrows it down.
static CANNOT_BE: LazyLock<[Regex; 6]> = LazyLock::new(|| {
    [
        // "There is no black-box construction"
        regex(concat!(
            r"(?:^|[.,;:]\s|\bthat\s|\b(?i:there\s+(?:is|are|exists?|can\s+be|could\s+be)|has|have|admits?)\s)\s*",
            r"(?i:(?:provably|in\s+general|then|thus|hence),?\s+)?(?i:no|not\s+any)\s+(?P<of>(?:[\w-]+\s+){0,7}?)",
            r"(?:X+|(?i:constructions?|reductions?|transformations?|compilers?|implementations?))\b",
        )),
        regex(r"(?i)\b(?:does|do|did|can|could)(?:\s?not|n't)\s+exist\b(?P<of>(?:\s+[\w-]+){0,8})"),
        regex(concat!(
            r"(?i)\b(?:can\s?not|can't|not\s+possible\s+to)\s+(?:be\s+)?(?P<of>(?:[\w-]+\s+)?)",
            r"(?:construct(?:ed)?|built|build|based?|obtain(?:ed)?|reali[sz]ed?|derived?|achieved?|instantiated?|reduced?|proven?|proved?)\b",
        )),
        regex(r"(?i)\bimpossib(?:le|ility)\b(?P<of>)"),
        regex(r"(?i)\b(?:separat(?:ed|ion|es)|rul(?:e|es|ed|ing)\s+out)\b(?P<of>)"),
        // Not "is not circular secure", which denies less.
        regex(concat!(
            r"\b(?i:is|are)\s+(?i:provably\s+)?(?i:not|never)\s+(?P<of>(?:(?i:an?|the|any|even|in|general|provably|black-box)\s+){0,3})",
            r"(?:X+|(?i:secure))\b|\b(?i:insecure)\b|\b(?i:is|are)\s+(?i:completely\s+|totally\s+)?(?i:broken)\b",
        )),
    ]
});

/// "no efficient adversary", which is what security means.
static NOBODY: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?i)\b(?:adversar(?:y|ies)|attackers?|attacks?|algorithms?|distinguishers?|forgers?|machines?|circuits?|provers?|party|parties|PPT|polynomial-time|loss|known|only|need|longer|more|other)\b",
    )
});

static NOT: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?i)\b(?:not|nor|neither|cannot|never|no|without|lacks?|fails?)\b|n't\b"));

static NOT_EVERY: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?i)\bnot\s+(?:only|just|merely|necessarily|more|less)\b"));

/// "It is not known whether", "remains an open problem". An order may well be
/// unknown, too.
static NOBODY_KNOWS: LazyLock<Regex> = LazyLock::new(|| {
    regex(concat!(
        r"(?i)\b(?:unknown|not\s+(?:yet\s+)?known)\s+(?:whether|if|how|to\s+(?:be|imply|yield|give|exist|follow|suffice))\b",
        r"|\bremains?\s+(?:unknown|unclear|to\s+be\s+seen)\b|\bopen\s+(?:problem|question)s?\b",
        r"|\bno\s+(?:[\w-]+\s+)?known\s+(?:[\w-]+\s+){0,2}?(?:construction|reduction|proof|separation|implication)s?\b",
        r"|\b(?:is|are|remains?|leaves?|left)\s+(?:it\s+)?(?:(?:still|currently|as|an?|wide)\s+)*open\b|\bconjectur(?:ed?|es)\b",
    ))
});

/// What is supposed is that something is not so: "If X does not exist".
static SUPPOSED_NOT: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?i)^\s*unless\b|\b(?:(?:does|do)(?:\s?not|n't)\s+(?:exist|hold)|(?:is|are)\s+(?:not\s+(?:hard|true|secure)|false|easy|broken|solvable)|there\s+(?:is|are)\s+no|no\s+X+)\b",
    )
});

/// "Let P be the", "Consider": what follows is what the statement is about.
static TOPIC: LazyLock<Regex> = LazyLock::new(|| {
    regex(r"(?i)^\s*(?:let|denote|fix|consider)\b(?:.{0,60}\b(?:be|denote|by))?\s*(?:(?:the|an?|our)\s+)?$")
});

/// Words that say no more than the names around them.
const PLAIN: &[&str] = &[
    "a",
    "achieve",
    "achieves",
    "against",
    "all",
    "also",
    "an",
    "and",
    "any",
    "are",
    "argument",
    "arguments",
    "as",
    "assume",
    "assuming",
    "assumption",
    "assumptions",
    "attack",
    "attacks",
    "based",
    "be",
    "bilinear",
    "black-box",
    "blackbox",
    "both",
    "but",
    "can",
    "cannot",
    "commitment",
    "commitments",
    "conjecture",
    "conjectured",
    "construct",
    "constructed",
    "construction",
    "constructions",
    "cryptosystem",
    "cryptosystems",
    "denote",
    "does",
    "do",
    "encryption",
    "enjoy",
    "enjoys",
    "every",
    "exist",
    "existence",
    "exists",
    "for",
    "from",
    "fully",
    "function",
    "functions",
    "furthermore",
    "generator",
    "give",
    "gives",
    "given",
    "group",
    "groups",
    "hard",
    "hardness",
    "has",
    "hash",
    "have",
    "hold",
    "holds",
    "if",
    "imply",
    "implies",
    "in",
    "insecure",
    "is",
    "it",
    "its",
    "let",
    "manner",
    "mode",
    "model",
    "moreover",
    "neither",
    "no",
    "nor",
    "not",
    "notion",
    "known",
    "obtained",
    "of",
    "offer",
    "offers",
    "on",
    "open",
    "or",
    "our",
    "problem",
    "problems",
    "proof",
    "proofs",
    "protocol",
    "provably",
    "provide",
    "provides",
    "question",
    "reduction",
    "reductions",
    "remains",
    "satisfies",
    "satisfy",
    "scheme",
    "schemes",
    "secure",
    "security",
    "sense",
    "signature",
    "signatures",
    "some",
    "standard",
    "still",
    "suppose",
    "system",
    "systems",
    "that",
    "the",
    "then",
    "there",
    "these",
    "this",
    "to",
    "transform",
    "under",
    "unknown",
    "way",
    "we",
    "well",
    "whether",
    "yet",
    // Said of notions that Kurt tells apart by them, or that all have.
    "computationally",
    "perfectly",
    "statistically",
    "strictly",
    "stronger",
    "than",
    "unconditionally",
];

/// Words of a list: "under LWE and the hardness of LPN".
const LISTING: &[&str] = &[
    "and",
    "or",
    "the",
    "a",
    "an",
    "any",
    "some",
    "of",
    "in",
    "both",
    "hardness",
    "security",
    "existence",
    "problem",
    "problems",
    "assumption",
    "assumptions",
];

/// Extracts a claim from a theorem-like statement.
pub fn extract_claim(kb: &KnowledgeBase, element: &str, statement: &str) -> Claim {
    let (norm, mentions) = kb.lexicon().find(statement);
    let said = Statement::new(kb, &norm, &mentions);
    let premise = said.premise();
    let front = if premise.at.start == 0 { premise.at.end } else { 0 };

    let mut c = Claim {
        element: element.to_string(),
        premise: norm[premise.at.clone()].trim().to_string(),
        conclusion: [&norm[..premise.at.start], &norm[premise.at.end..]].concat().trim().to_string(),
        plain: said.is_plain(),
        ..Claim::default()
    };
    let lower = norm.to_lowercase();
    if lower.contains("non-black-box") || lower.contains("non black-box") || lower.contains("nonblack-box") {
        c.black_box = Some(false);
    } else if ["black-box", "black box", "generic reduction"].iter().any(|w| lower.contains(w)) || premise.relative {
        c.black_box = Some(true);
    }
    for q in [
        "tight",
        "statistical",
        "perfect",
        "computational",
        "adaptive",
        "selective",
        "post-quantum",
        "concrete",
        "unconditional",
    ] {
        if lower.contains(q) {
            c.qualifiers.push(q.to_string());
        }
    }

    c.open = NOBODY_KNOWS.is_match(&norm);
    let denial = said.denial(front, &premise);
    c.negative = denial.is_some();
    let mut met = true;
    // The notions of what is supposed: "from any IND-CCA2 secure scheme".
    let mut supposed_of_it = Vec::new();
    for (i, (m, kind)) in said.names.iter().enumerate() {
        let in_premise = premise.at.contains(&m.start);
        // "If an adversary breaks X" does not suppose X.
        let attacked = premise.attack.is_some_and(|at| m.start >= at);
        let floor = if m.start >= front { front } else { 0 };
        let supposed = in_premise || !attacked && said.is_cued(i, floor, &premise);
        match kind {
            Kind::Model => push(&mut c.models, &m.concept),
            Kind::Assumption => {
                if supposed || premise.at.is_empty() || premise.attack.is_some() && !attacked {
                    push(&mut c.assumptions, &m.concept);
                } else if premise.implies || attacked || said.follows(i, &premise) {
                    push(&mut c.achieves, &m.concept);
                }
            }
            Kind::Primitive => push(if supposed { &mut c.assumptions } else { &mut c.achieves }, &m.concept),
            Kind::Construction | Kind::Protocol => {
                push(if supposed { &mut c.uses } else { &mut c.subjects }, &m.concept);
            }
            Kind::Notion if in_premise => push(&mut supposed_of_it, &m.concept),
            Kind::Notion => {
                met = said.is_met(i, front, denial.as_ref(), met);
                let what = said.flavour(i).unwrap_or(&m.concept);
                push(
                    match (met, what == m.concept) {
                        (false, _) => &mut c.denied,
                        (true, true) => &mut c.notions,
                        (true, false) => &mut c.achieves,
                    },
                    what,
                );
            }
            _ => {}
        }
    }
    // "Let P be the ElGamal encryption scheme. Then P is ..."
    if c.subjects.is_empty()
        && let Some(topic) = said.topic(front)
    {
        c.uses.retain(|x| *x != topic);
        c.subjects.push(topic);
    }
    c.outright = c.plain || premise.attack.is_some_and(|at| said.is_attack_on_itself(at));
    refine(kb, &mut c.achieves, &c.notions);
    refine(kb, &mut c.assumptions, &supposed_of_it);
    // "IND-CPA security implies ..."
    if premise.implies && c.assumptions.is_empty() {
        c.assumptions = supposed_of_it;
    }
    // "If X does not exist, then neither does Y": Y gives X.
    if premise.attack.is_none() && SUPPOSED_NOT.is_match(&said.masked[premise.at.clone()]) {
        c.plain = false;
        let (x, y) = (std::mem::take(&mut c.assumptions), std::mem::take(&mut c.achieves));
        if std::mem::take(&mut c.negative) {
            (c.assumptions, c.achieves) = (y, x);
        }
    }
    // A primitive that is both assumed and achieved is assumed.
    c.achieves.retain(|a| !c.assumptions.contains(a));
    c
}

pub(crate) fn push(v: &mut Vec<String>, id: &str) {
    if !v.iter().any(|x| x == id) {
        v.push(id.to_string());
    }
}

/// What a statement supposes.
#[derive(Default)]
struct Premise {
    at: Range<usize>,
    /// The rest is said to follow from it: "One-way functions imply ...".
    implies: bool,
    /// It holds relative to an oracle, and the rest does not.
    relative: bool,
    /// Where the rest speaks of an attack, which gives one on the premise.
    attack: Option<usize>,
}

/// A statement and the concepts it names, in the order of the text.
struct Statement<'a> {
    text: &'a str,
    names: Vec<(&'a Mention, Kind)>,
    /// The text with `X` for what is assumed or constructed, `N` for notions
    /// and `M` for models, at the same places.
    masked: String,
    /// `names` that are commitments, or notions of them.
    commitments: bool,
}

impl<'a> Statement<'a> {
    fn new(kb: &KnowledgeBase, text: &'a str, mentions: &'a [Mention]) -> Self {
        use Kind::{Assumption, Construction, Model, Notion, Primitive, Protocol};
        let kind = |m: &Mention| kb.concept(&m.concept).map(|c| c.kind);
        let part = |k: &Kind| matches!(k, Assumption | Construction | Model | Notion | Primitive | Protocol);
        let names: Vec<(&Mention, Kind)> = mentions.iter().filter_map(|m| Some((m, kind(m).filter(part)?))).collect();
        let mut masked = String::with_capacity(text.len());
        for (m, kind) in &names {
            if m.start < masked.len() {
                continue;
            }
            masked.push_str(&text[masked.len()..m.start]);
            let letter = match kind {
                Kind::Notion => "N",
                Kind::Model => "M",
                _ => "X",
            };
            masked.push_str(&letter.repeat(m.end - m.start));
        }
        masked.push_str(&text[masked.len()..]);
        let commitments = text.to_lowercase().contains("commitment");
        Statement { text, names, masked, commitments }
    }

    fn premise(&self) -> Premise {
        if let Some((attack, gives)) = self.reduction() {
            return Premise { at: gives..self.text.len(), attack: Some(attack), ..Premise::default() };
        }
        let front = self.supposed();
        let rest = &self.text[front..];
        if let Some(p) = RELATIVE.captures(rest).and_then(|c| c.name("p")) {
            return Premise { at: front + p.start()..front + p.end(), relative: true, ..Premise::default() };
        }
        if let Some(verb) = self.implication(front) {
            return Premise { at: 0..verb, implies: true, ..Premise::default() };
        }
        let at = if front > 0 { 0..front } else { self.clause().unwrap_or_default() };
        Premise { at, ..Premise::default() }
    }

    /// "Let A be an adversary against X. Then there is an algorithm that
    /// solves Y": where the attack is, and where what it gives.
    fn reduction(&self) -> Option<(usize, usize)> {
        let attack = ATTACK.find(&self.masked)?;
        let gives = GIVES_ATTACK.find_at(&self.masked, attack.end())?.start();
        let any = |r: Range<usize>| self.names.iter().any(|(m, k)| r.contains(&m.start) && *k != Kind::Model);
        (any(0..gives) && any(gives..self.text.len())).then_some((attack.start(), gives))
    }

    /// "breaks the scheme", and not "breaks the anonymity of the scheme".
    fn is_attack_on_itself(&self, attack: usize) -> bool {
        let Some(m) = ATTACK.find_at(&self.masked, attack) else { return false };
        let rest = &self.masked[m.end()..];
        rest.find('X').is_some_and(|x| {
            rest[..x]
                .split_whitespace()
                .all(|w| ["the", "a", "an", "any", "our", "security", "of"].contains(&word(w).as_str()))
        })
    }

    /// Whether assumption `i`, which is not among what is supposed, is said to
    /// follow from it: "a reduction from CDH to DDH", "then DDH holds".
    fn follows(&self, i: usize, premise: &Premise) -> bool {
        let m = self.names[i].0;
        let before = |to: usize| self.text[..to].trim_end();
        let reduced = premise.at.end <= m.start
            && REDUCTION.is_match(before(premise.at.start))
            && self.text[premise.at.end..m.start].trim_start().to_lowercase().starts_with("to ");
        reduced || HOLDS.is_match(&self.text[m.end..])
    }

    /// Where the clauses at the front end that say what is supposed: "Let G
    /// be a group.", "If X holds, then", "In the random oracle model,".
    fn supposed(&self) -> usize {
        let mut at = 0;
        loop {
            let rest = &self.text[at..];
            let end = sentence_end(rest);
            let sentence = &rest[..end.unwrap_or(rest.len())];
            let clause = [&IF_THEN, &IF_COMMA, &THEN].iter().find_map(|r| r.find(sentence)).map(|m| {
                // "Assuming LWE, LPN, and SXDH,"
                let (mut n, masked) = (m.end(), &self.masked[at..][..sentence.len()]);
                while let Some((part, _)) = masked[n..].split_once(',')
                    && part.contains('X')
                    && is_list(part)
                {
                    n += part.len() + 1;
                }
                n
            });
            let next = clause.or(end.filter(|_| LET.is_match(sentence)));
            match next {
                Some(n) if rest[n..].chars().any(char::is_alphabetic) => at += n,
                _ => return at,
            }
        }
    }

    /// "One-way functions imply pseudorandom generators": where the verb is.
    fn implication(&self, front: usize) -> Option<usize> {
        let rest = &self.text[front..];
        let verb = IMPLIES.find(&rest[..sentence_end(rest).unwrap_or(rest.len())])?;
        let at = front + verb.start();
        let kinds = |r: Range<usize>| self.names.iter().filter(move |(m, _)| r.contains(&m.start)).map(|(_, k)| *k);
        let said = |k: &Kind| matches!(k, Kind::Primitive | Kind::Assumption | Kind::Notion);
        let before = kinds(front..at).any(|k| said(&k)) && kinds(front..at).all(|k| said(&k) || k == Kind::Model);
        (before && kinds(at..self.text.len()).any(|k| k != Kind::Model)).then_some(at)
    }

    /// "... is secure under the DDH assumption": where the clause is.
    fn clause(&self) -> Option<Range<usize>> {
        let cue = ASSUMPTION_CUE.find_iter(self.text).find(|m| {
            // Not "secure under chosen-ciphertext attacks".
            let next = self.names.iter().find(|(n, _)| n.start >= m.end());
            let near = |n: &Mention| self.text[m.end()..n.start].split_whitespace().count() < 3;
            let attack = m.as_str().to_lowercase().ends_with("under")
                && next.is_some_and(|(n, k)| *k == Kind::Notion && near(n));
            m.start() > 10 && !attack
        })?;
        let rest = &self.masked[cue.end()..];
        let mut end = sentence_end(rest).unwrap_or(rest.len());
        let first = rest.find('X').unwrap_or(end);
        let mut cut = |words: &[&str]| {
            for w in words {
                let at = rest[..end].match_indices(w).map(|(i, _)| i).find(|i| *i > first);
                end = at.unwrap_or(end);
            }
        };
        cut(&[" but ", " while ", " whereas ", ";", ", then ", " then "]);
        if !is_clause(cue.as_str(), rest) {
            cut(&[" is ", " are ", " exist", " does ", " do ", " can", " implies ", " imply "]);
        }
        // "a transformation from X to Y"; a reduction may go either way.
        let made = |w: &str| self.text[..cue.start()].to_lowercase().contains(w);
        let of_a_problem =
            self.names.iter().find(|(m, _)| m.start >= cue.end()).is_some_and(|x| x.1 == Kind::Assumption);
        let ways = ["transform", "compil", "conver", "construction", "upgrad", "turn", "boost"];
        if cue.as_str().eq_ignore_ascii_case("from") && (ways.iter().any(|w| made(w)) || of_a_problem) {
            cut(&[" to "]);
        }
        Some(cue.start()..cue.end() + end)
    }

    /// Whether a word before the name ("under", "assuming", "from") says that
    /// it is assumed. `floor`: where to stop looking.
    fn is_cued(&self, i: usize, floor: usize, premise: &Premise) -> bool {
        let (m, kind) = self.names[i];
        let Some(cue) = ASSUMPTION_CUE.find_iter(&self.text[floor..m.start]).last() else { return false };
        // "The hardness of X implies the hardness of Y."
        if premise.implies && cue.as_str().to_lowercase().starts_with("hardness") {
            return false;
        }
        let between = &self.masked[floor + cue.end()..m.start];
        if between.len() > 80 || sentence_end(between).is_some() {
            return false;
        }
        let clause = is_clause(cue.as_str(), between);
        const ENDS: [&str; 17] = [
            "is",
            "are",
            "exist",
            "exists",
            "one",
            "we",
            "there",
            "can",
            "cannot",
            "imply",
            "implies",
            "to",
            "does",
            "do",
            "achieves",
            "satisfies",
            "holds",
        ];
        let over = |w: &str| w == "then" || w == "but" || !clause && ENDS.contains(&w);
        if between.split_whitespace().any(|w| over(&word(w))) {
            return false;
        }
        // After a comma only the next one of a list.
        let scheme = matches!(kind, Kind::Construction | Kind::Protocol);
        between
            .split(',')
            .skip(1)
            .all(|part| !scheme && (is_list(part) || clause && part.trim_start().starts_with("and ")))
    }

    /// Where the statement says that something cannot be.
    fn denial(&self, front: usize, premise: &Premise) -> Option<Range<usize>> {
        if premise.relative {
            return Some(premise.at.end..premise.at.end);
        }
        if premise.implies {
            let verb = IMPLIES.find_at(self.text, premise.at.end)?;
            return (NOT.is_match(verb.as_str()) || verb.as_str().contains("insufficient")).then(|| verb.range());
        }
        CANNOT_BE.iter().find_map(|r| {
            let c = r.captures_at(&self.masked, front)?;
            let (all, of) = (c.get(0)?, c.name("of"));
            let narrowed = of.map_or("", |m| m.as_str());
            let words = all.start()..of.map_or(all.end(), |m| m.start());
            (!NOBODY.is_match(narrowed)).then_some(words)
        })
    }

    /// Whether the statement says that notion `i` is met. `before`: what it
    /// says of the last one.
    fn is_met(&self, i: usize, front: usize, denial: Option<&Range<usize>>, before: bool) -> bool {
        let to = self.names[i].0.start;
        let last = i.checked_sub(1).map(|j| &self.names[j]).filter(|(m, _)| m.end >= front && m.end <= to);
        let from = last.map_or(front.min(to), |(m, _)| m.end);
        // What says that there is no such thing has been said.
        let from = denial.filter(|d| d.start >= from && d.end <= to).map_or(from, |d| d.end);
        let gap = &self.masked[from..to];
        if let Some((_, after)) = gap.rsplit_once("but") {
            return !NOT.is_match(after);
        }
        if NOT.is_match(gap) {
            return NOBODY.is_match(gap) || NOT_EVERY.is_match(gap);
        }
        let plain = ["and", "or", "as", "well", "also", "even", "the", "security", "secure", "sense", "of", "in", "a"];
        let goes_on = gap.split_whitespace().all(|w| word(w).is_empty() || plain.contains(&word(w).as_str()));
        !goes_on || before || last.is_none_or(|(_, k)| *k != Kind::Notion)
    }

    /// "Statistically binding" is more than binding: the primitive for it.
    fn flavour(&self, i: usize) -> Option<&'static str> {
        let before = self.text[..self.names[i].0.start].trim_end_matches([' ', '-']).to_lowercase();
        let strong = ["statistically", "perfectly", "unconditionally", "statistical", "perfect", "unconditional"];
        if !self.commitments || !strong.iter().any(|w| before.ends_with(w)) {
            return None;
        }
        match self.names[i].0.concept.as_str() {
            "hiding" => Some("commitment_sh"),
            "binding" => Some("commitment_sb"),
            _ => None,
        }
    }

    /// The construction that the first words introduce as what the statement
    /// is about, if it is the only one.
    fn topic(&self, front: usize) -> Option<String> {
        let schemes = |k: &Kind| matches!(k, Kind::Construction | Kind::Protocol);
        let mut named = self.names.iter().filter(|(m, k)| m.start < front && schemes(k));
        let (Some((m, _)), None) = (named.next(), named.next()) else { return None };
        let mut start = 0;
        while let Some(n) = sentence_end(&self.text[start..]).filter(|n| start + n <= m.start) {
            start += n;
        }
        TOPIC.is_match(&self.text[start..m.start]).then(|| m.concept.clone())
    }

    fn is_plain(&self) -> bool {
        self.masked.split(|c: char| c.is_whitespace() || ",;:()[]\"".contains(c)).all(|w| {
            let w = w.trim_matches(|c: char| !c.is_alphanumeric());
            // Names, and symbols of all kinds.
            let name = w.chars().all(|c| c == w.chars().next().unwrap_or(c)) && w.starts_with(['X', 'N', 'M']);
            let symbol = w.chars().count() < 2 || !w.is_ascii();
            name || symbol || PLAIN.contains(&w.to_lowercase().as_str())
        })
    }
}

/// A word without the signs around it.
fn word(w: &str) -> String {
    w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase()
}

/// "LWE and the hardness of LPN", of a masked text.
fn is_list(part: &str) -> bool {
    part.split_whitespace()
        .all(|w| w.starts_with(['X', 'M']) || word(w).is_empty() || LISTING.contains(&word(w).as_str()))
}

/// Whether a whole clause follows the word, with a verb of its own: "if DDH is
/// hard", "under the assumption that". Not "from one-way functions".
fn is_clause(cue: &str, rest: &str) -> bool {
    let cue = cue.to_lowercase();
    ["if", "assuming", "provided", "given"].iter().any(|w| cue.ends_with(w))
        || rest.trim_start().to_lowercase().starts_with("the assumption that")
}

/// Where the first sentence ends and another one starts, if one does.
fn sentence_end(text: &str) -> Option<usize> {
    let mut depth = 0i32;
    let mut at = 0;
    for (i, c) in text.char_indices() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = (depth - 1).max(0),
            '.' if depth == 0 => {
                let rest = &text[i + 1..];
                let word = text[at..i].rsplit([' ', '\n', '(']).next().unwrap_or("").to_lowercase();
                let next = rest.trim_start();
                if rest.len() == next.len() || next.is_empty() || next.starts_with(char::is_lowercase) {
                    continue;
                }
                if !crate::explain::ABBREVIATIONS.contains(&word.as_str()) {
                    return Some(i + 1 + rest.len() - next.len());
                }
                at = i + 1;
            }
            _ => {}
        }
    }
    None
}

/// Upgrades primitives by their notions (PKE + IND-CCA2 → CCA-secure PKE),
/// using the `refines` metadata of concepts.
fn refine(kb: &KnowledgeBase, primitives: &mut Vec<String>, notions: &[String]) {
    for concept in kb.concepts() {
        if let Some(r) = &concept.refines
            && notions.contains(&r.notion)
            && let Some(i) = primitives.iter().position(|p| *p == r.base)
        {
            primitives.remove(i);
            push(primitives, &concept.id);
        }
    }
}

/// Those of the concepts from which all the others follow by black-box
/// constructions. Used to apply black-box separations to claims with several
/// assumptions soundly.
pub fn claim_sources(kb: &KnowledgeBase, given: &[String]) -> Vec<String> {
    let all: BTreeSet<&String> = given.iter().filter(|z| given.iter().all(|a| kb.bb_implies(z, a))).collect();
    all.into_iter().cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kb() -> KnowledgeBase {
        KnowledgeBase::load().unwrap()
    }

    #[test]
    fn extracts_premise_and_conclusion() {
        let kb = kb();
        let c = extract_claim(
            &kb,
            "theorem-3",
            "Assuming one-way functions exist, there is a fully black-box construction of public-key encryption that is IND-CPA secure.",
        );
        assert_eq!(c.assumptions, vec!["owf"]);
        assert_eq!(c.achieves, vec!["pke"]);
        assert_eq!(c.notions, vec!["ind_cpa"]);
        assert_eq!(c.black_box, Some(true));

        let c = extract_claim(
            &kb,
            "theorem-1",
            "The scheme is an IND-CCA2 secure public-key encryption scheme under the DDH assumption.",
        );
        assert_eq!(c.assumptions, vec!["ddh"]);
        assert_eq!(c.achieves, vec!["pke_cca"]);

        let c = extract_claim(
            &kb,
            "theorem-2",
            "In the random oracle model, the Fiat-Shamir transform of the Schnorr identification protocol is an EUF-CMA secure signature scheme under the discrete logarithm assumption.",
        );
        assert_eq!(c.models, vec!["rom"]);
        assert_eq!(c.assumptions, vec!["dl"]);
        assert_eq!(c.achieves, vec!["signature"]);
        assert_eq!(c.subjects, vec!["fiat_shamir", "schnorr"]);
    }

    /// "dl in rom => schnorr: euf_cma (black-box)", with "=/=>" where the
    /// statement says that there is no such thing.
    fn reading(c: &Claim) -> String {
        let mut out = c.assumptions.join(" + ");
        let mut add = |before: &str, ids: &[String], with: &str, after: &str| {
            if !ids.is_empty() {
                let space = if out.is_empty() { "" } else { " " };
                out = format!("{out}{space}{before}{}{after}", ids.join(with));
            }
        };
        add("in ", &c.models, " + ", "");
        add("", &[if c.negative { "=/=>".into() } else { "=>".to_string() }], "", "");
        add("", &c.subjects, " + ", ":");
        add("", &[c.achieves.clone(), c.notions.clone()].concat(), ", ", "");
        add("not ", &c.denied, ", ", "");
        if c.black_box == Some(true) { format!("{out} (black-box)") } else { out }
    }

    #[test]
    fn statements_are_read_for_what_they_say() {
        let kb = kb();
        for (statement, expected) in [
            (
                "There is no fully black-box construction of key agreement from one-way functions.",
                "owf =/=> key_agreement (black-box)",
            ),
            (
                "Collision-resistant hash functions cannot be constructed from one-way permutations in a black-box manner.",
                "owp =/=> crhf (black-box)",
            ),
            ("Pseudorandom functions cannot be constructed from one-way functions.", "owf =/=> prf"),
            (
                "It is impossible to construct key agreement from one-way functions in a black-box way.",
                "owf =/=> key_agreement (black-box)",
            ),
            (
                "We rule out black-box constructions of collision-resistant hash functions from one-way permutations.",
                "owp =/=> crhf (black-box)",
            ),
            ("Key agreement is black-box separated from one-way functions.", "owf =/=> key_agreement (black-box)"),
            (
                "There is an oracle relative to which one-way functions exist but key agreement does not.",
                "owf =/=> key_agreement (black-box)",
            ),
            (
                "There is a black-box separation between key agreement and one-way functions.",
                "=/=> key_agreement, owf (black-box)",
            ),
            ("The hardness of CDH does not imply the hardness of DDH.", "cdh =/=> ddh"),
            ("There is no generic reduction from CDH to DDH.", "cdh =/=> ddh (black-box)"),
            ("Under CDH, the DDH assumption holds.", "cdh => ddh"),
            ("The existence of one-way functions implies the existence of digital signatures.", "owf => signature"),
            (
                "If one-way functions do not exist, then there is no secure digital signature scheme.",
                "signature => owf",
            ),
            ("There are no digital signatures unless one-way functions exist.", "signature => owf"),
            ("Unless one-way functions exist, there are no pseudorandom generators.", "prg => owf"),
            (
                "Let f be a one-way function. There is a pseudorandom generator that makes black-box use of f.",
                "owf => prg (black-box)",
            ),
            (
                "Assuming the subexponential hardness of LWE, LPN and PRGs in NC0, and SXDH, there exists indistinguishability obfuscation.",
                "lwe + lpn + prg_nc0 + sxdh => io",
            ),
            (
                "In the random oracle model and under the discrete logarithm assumption, the Schnorr signature scheme is EUF-CMA secure.",
                "dl in rom => schnorr: euf_cma",
            ),
            (
                "Let Π be the ElGamal encryption scheme. If the DDH assumption holds, then Π is IND-CPA secure.",
                "ddh => elgamal: ind_cpa",
            ),
            (
                "The Cramer-Shoup scheme is secure under chosen-ciphertext attacks, assuming DDH.",
                "ddh => cramer_shoup: ind_cca2",
            ),
            (
                "The ElGamal encryption scheme is IND-CPA secure under the DDH assumption but not IND-CCA2 secure.",
                "ddh => elgamal: ind_cpa not ind_cca2",
            ),
            ("The Paillier cryptosystem is neither IND-CCA2 nor NM-CPA secure.", "=> paillier: not ind_cca2, nm_cpa"),
            ("ElGamal is not only IND-CPA secure but also IND-CCA2 secure.", "=> elgamal: ind_cpa, ind_cca2"),
            (
                "There is no efficient adversary that breaks the IND-CPA security of ElGamal under the DDH assumption.",
                "ddh => elgamal: ind_cpa",
            ),
            ("There is no IND-CCA2 secure fully homomorphic encryption scheme.", "=/=> fhe, ind_cca2"),
            ("Fully homomorphic encryption cannot be IND-CCA2 secure.", "=> fhe not ind_cca2"),
            (
                "Assuming SXDH, there exists an IND-CPA secure public-key encryption scheme that is not circular secure.",
                "sxdh => pke, ind_cpa",
            ),
            (
                "The Pedersen commitment is perfectly hiding and computationally binding under the discrete logarithm assumption.",
                "dl => pedersen: commitment_sh, binding",
            ),
            (
                "A statistically hiding commitment scheme cannot be statistically binding.",
                "=> commitment_sh not commitment_sb",
            ),
            (
                "There is a black-box transformation from any IND-CPA secure public-key encryption scheme to an IND-CCA2 secure public-key encryption scheme in the random oracle model.",
                "pke in rom => pke_cca, ind_cca2 (black-box)",
            ),
            (
                "Let A be an adversary against the EUF-CMA security of the Schnorr signature scheme making at most q queries to the random oracle. Then there is an algorithm B that solves the discrete logarithm problem with probability at least e^2/q.",
                "dl in random_oracle => schnorr: euf_cma",
            ),
            (
                "For every PPT adversary A against the IND-CCA2 security of the Cramer-Shoup encryption scheme there exist adversaries B1 against DDH and B2 against the universal one-way hash function such that Adv(A) is at most Adv(B1) + Adv(B2).",
                "ddh + uowhf => cramer_shoup: ind_cca2",
            ),
            ("If there is an algorithm that solves CDH, then there is an algorithm that solves DL.", "dl => cdh"),
            (
                "Any adversary that breaks the one-time signature scheme can be turned into one that breaks the one-way function.",
                "owf => ots",
            ),
            (
                "Suppose there is a polynomial-time algorithm that breaks ElGamal encryption. Then the DDH problem is easy.",
                "ddh => elgamal:",
            ),
            ("IND-CPA security does not imply IND-CCA2 security.", "ind_cpa =/=> ind_cca2"),
            (
                "If there exists an IND-CCA2 secure public-key encryption scheme, then there exists key agreement.",
                "pke_cca => key_agreement",
            ),
        ] {
            assert_eq!(reading(&extract_claim(&kb, "theorem-1", statement)), expected, "{statement}");
        }
    }

    #[test]
    fn a_claim_is_shown_as_it_was_read() {
        let kb = kb();
        let shown = |statement: &str| -> String {
            let pieces = extract_claim(&kb, "theorem-1", statement).reading(&kb);
            pieces
                .iter()
                .map(|p| if p.tag { format!("[{}]", p.text) } else { p.text.clone() })
                .collect::<Vec<_>>()
                .join(" ")
        };
        for (statement, expected) in [
            (
                "The ElGamal encryption scheme is IND-CPA secure under the DDH assumption but not IND-CCA2 secure.",
                "Decisional Diffie-Hellman ⇒ ElGamal encryption : IND-CPA , not IND-CCA2",
            ),
            (
                "There is no fully black-box construction of key agreement from one-way functions.",
                "One-way function ⇏ key agreement [black-box]",
            ),
            (
                "There is a black-box separation between key agreement and one-way functions.",
                "Key agreement ⇎ one-way function [black-box]",
            ),
            (
                "There is no IND-CCA2 secure fully homomorphic encryption scheme.",
                "No fully homomorphic encryption , IND-CCA2",
            ),
            ("Textbook RSA encryption is insecure.", "Textbook RSA : not secure"),
            (
                "It is an open question whether ElGamal is IND-CCA2 secure.",
                "ElGamal encryption : IND-CCA2 [said to be open]",
            ),
            (
                "In the random oracle model, assuming DL, the Schnorr signature scheme is secure.",
                "Discrete logarithm ⇒ Schnorr identification and signatures : secure [random oracle model]",
            ),
            ("IND-CPA security does not imply IND-CCA2 security.", "IND-CPA ⇏ IND-CCA2"),
            ("Assuming DDH, the protocol of Figure 2 is secure.", "Decisional Diffie-Hellman ⇒ …"),
            ("The algorithm terminates.", ""),
        ] {
            assert_eq!(shown(statement), expected, "{statement}");
        }
    }

    #[test]
    fn tells_what_nobody_knows_from_what_is_unknown_to_someone() {
        let kb = kb();
        for (statement, open) in [
            ("It is not known whether public-key encryption can be based on one-way functions.", true),
            ("It is an open problem whether one-way functions imply public-key encryption.", true),
            ("There is no known construction of indistinguishability obfuscation from LWE.", true),
            ("We conjecture that LWE implies witness encryption.", true),
            ("LWE is not known to imply witness encryption.", true),
            ("In a group of unknown order, the RSA assumption implies one-way functions.", false),
            (
                "If the factorisation of N is unknown to the adversary, the RSA assumption implies one-way functions.",
                false,
            ),
            ("The commitment scheme is binding if nobody can open a commitment in two ways.", false),
        ] {
            assert_eq!(extract_claim(&kb, "theorem-1", statement).open, open, "{statement}");
        }
    }

    #[test]
    fn sources_respect_black_box_closure() {
        let kb = kb();
        let sources = |of: &[&str]| claim_sources(&kb, &of.iter().map(|x| x.to_string()).collect::<Vec<_>>());
        assert_eq!(sources(&["owf", "random_oracle"]), vec!["random_oracle"]);
        assert_eq!(sources(&["owf", "lwe"]), vec!["lwe"]);
        assert_eq!(sources(&["ddh", "lwe"]), Vec::<String>::new());
    }
}
