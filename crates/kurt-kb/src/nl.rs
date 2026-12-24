//! A small, transparent natural-language front end.
//!
//! A question is cut into the concepts it names and the words between them.
//! What it asks then follows from the kinds of these concepts: whether one
//! primitive yields another, whether a construction relies on an assumption,
//! whether one class lies in another. The query is always shown to the user,
//! in words and in Kurt Logic, so the translation can be checked and
//! corrected. Nothing here is trusted: answers still come from the engine and
//! are certified by the kernel.

use kurt_kernel::Term;
use serde::Serialize;

use crate::maps::{asks_whether_it_stands, clause, noun, sentence};
use crate::{Kind, KnowledgeBase, normalize};

/// What sort of answer a question wants.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "intent", rename_all = "snake_case")]
pub enum Intent {
    /// Is it so?
    Whether,
    /// Which ones?
    Which,
    /// What is this?
    Explain {
        of: String,
    },
    /// Which of Impagliazzo's worlds remain?
    Worlds,
    /// What do the hypotheses change?
    WhatIf,
    /// The question was already a Kurt Logic query.
    Query,
    Unknown,
}

#[derive(Clone, Debug, Serialize)]
pub struct Interpretation {
    pub intent: Intent,
    /// The Kurt Logic query to run. None for a question about what follows
    /// from the hypotheses, and for one that was not understood.
    pub query: Option<String>,
    pub hypotheses: Vec<String>,
    pub concepts: Vec<String>,
    /// How the question was read, in words.
    pub reading: String,
}

pub fn interpret(kb: &KnowledgeBase, question: &str) -> Interpretation {
    let q = normalize(question.trim());
    if looks_like_query(&q) && kurt_logic::parse_query(&q).is_ok() {
        return Interpretation {
            intent: Intent::Query,
            query: Some(q.trim_start_matches("?-").trim().to_string()),
            hypotheses: Vec::new(),
            concepts: Vec::new(),
            reading: "Kurt Logic query".into(),
        };
    }

    let (clauses, main) = split_hypotheses(kb, &without_preamble(&q));
    let mut hypotheses: Vec<String> = Vec::new();
    let mut suppose = |more: Vec<String>| {
        for h in more {
            if !hypotheses.contains(&h) {
                hypotheses.push(h);
            }
        }
    };
    for clause in &clauses {
        suppose(parse_statements(kb, clause));
    }
    let mut asked = Asked::new(kb, &main);
    suppose(asked.take_world());
    let supposed = !clauses.is_empty() || asked.in_world;

    let mut read = asked.read(supposed);
    suppose(std::mem::take(&mut read.given));
    if read.intent == Intent::WhatIf && hypotheses.is_empty() {
        // "What if the sky falls?"
        read = Read::unknown();
    }
    let concepts = asked.spots.iter().fold(Vec::new(), |mut out: Vec<String>, s| {
        if !out.contains(&s.id) {
            out.push(s.id.clone());
        }
        out
    });
    let query = (!read.goals.is_empty()).then(|| read.goals.join(", "));
    let mut reading = describe(kb, &read.intent, query.as_deref(), &hypotheses);
    if matches!(read.intent, Intent::Whether | Intent::Which) {
        let left: Vec<String> =
            asked.left_out(&read.goals, &hypotheses).iter().map(|s| noun(kb, &Term::sym(&s.id)).0).collect();
        if !left.is_empty() {
            reading.push_str(&format!(" Not taken into account: {}.", left.join(", ")));
        }
    }
    Interpretation { intent: read.intent, query, hypotheses, concepts, reading }
}

// ------------------------------------------------------------- the question

/// A concept named in the question.
#[derive(Clone, Debug)]
struct Spot {
    id: String,
    kind: Kind,
    /// Byte offsets into the text.
    start: usize,
    end: usize,
}

impl Spot {
    fn is_scheme(&self) -> bool {
        matches!(self.kind, Kind::Construction | Kind::Protocol)
    }

    /// Whether it can exist, or be hard, so that others can be built from it.
    fn is_source(&self) -> bool {
        matches!(self.kind, Kind::Primitive | Kind::Assumption | Kind::Model)
    }
}

/// What the words between two concepts say about them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pivot {
    /// "OWFs give PRGs", "PRGs into signatures".
    Gives,
    /// "PRGs from OWFs", "encryption based on LWE".
    From,
    /// "PLONK uses KZG", "Groth16 relies on q-DLOG".
    Needs,
    /// "PRGs and OWFs are equivalent".
    Same,
    /// "a separation between OWFs and PKE".
    Apart,
}

/// How a question was read: what to ask, and what it takes for granted.
struct Read {
    intent: Intent,
    goals: Vec<String>,
    given: Vec<String>,
}

impl Read {
    fn whether(goal: String) -> Read {
        Read { intent: Intent::Whether, goals: vec![goal], given: Vec::new() }
    }

    fn which(goals: Vec<String>) -> Read {
        Read { intent: Intent::Which, goals, given: Vec::new() }
    }

    fn explain(id: &str) -> Read {
        Read { intent: Intent::Explain { of: id.into() }, goals: vec![format!("kind({id}, K)")], given: Vec::new() }
    }

    fn unknown() -> Read {
        Read { intent: Intent::Unknown, goals: Vec::new(), given: Vec::new() }
    }

    fn given(mut self, given: Vec<String>) -> Read {
        self.given = given;
        self
    }
}

struct Asked<'a> {
    kb: &'a KnowledgeBase,
    text: String,
    /// The text in lower case, at the same offsets.
    lower: String,
    spots: Vec<Spot>,
    /// Said of the rest, and no subject of its own: "tight", "post-quantum".
    how: Vec<Spot>,
    in_world: bool,
}

/// Verbs that say that the left side has the right side for a consequence.
const IMPLIES: [&str; 14] = [
    "imply",
    "implies",
    "yield",
    "yields",
    "entail",
    "entails",
    "mean that",
    "means that",
    "lead to",
    "leads to",
    "=>",
    "->",
    "⇒",
    "→",
];

const QUANTUM: [&str; 6] = ["quantum", "quantumly", "post-quantum", "postquantum", "shor", "shor's"];

/// Of these, the words that ask for safety and not for attacks.
const QUANTUM_SAFE: [&str; 14] = [
    "post-quantum",
    "postquantum",
    "post quantum",
    "quantum-safe",
    "quantum safe",
    "quantum-secure",
    "quantum-resistant",
    "quantum resistant",
    "resist",
    "resists",
    "survive*",
    "secure",
    "safe",
    "withstand",
];

const SETUP: [&str; 4] = ["setup", "transparent", "trusted", "ceremony"];

impl<'a> Asked<'a> {
    fn new(kb: &'a KnowledgeBase, text: &str) -> Asked<'a> {
        let lower = text.to_ascii_lowercase();
        let (spots, how) = named(kb, text, &lower);
        Asked { kb, text: text.to_string(), lower, spots, how, in_world: false }
    }

    fn says(&self, phrases: &[&str]) -> bool {
        says(&self.lower, phrases)
    }

    /// What was named and is not in the query. The answer says nothing about
    /// it, and the reader should know.
    fn left_out(&self, goals: &[String], given: &[String]) -> Vec<&Spot> {
        let asked: Vec<Term> = goals.iter().chain(given).filter_map(|g| Term::parse(g).ok()).collect();
        let is = |names: &[&str]| asked.iter().any(|t| t.functor().is_some_and(|(n, _)| names.contains(&n)));
        // Families of constructions, and barriers, stand for what they concern.
        if is(&["tagged", "barrier"]) {
            return Vec::new();
        }
        let there = |id: &str| asked.iter().any(|t| t.args().iter().any(|a| *a == Term::sym(id)));
        let taken = |s: &Spot| match s.id.as_str() {
            "black_box_separation" => is(&["implies_bb", "bb_separated"]),
            "post_quantum_security" => {
                is(&["pq_plausible", "pq_alternative", "quantum_vulnerable", "broken_by_quantum"])
            }
            "falsifiability" => is(&["falsifiable"]),
            "crs_model" => is(&["setup"]) || there("crs_model"),
            "rom" | "random_oracle" => there("rom") || there("random_oracle"),
            id => there(id) || there(&self.primitive(s)),
        };
        let mut out: Vec<&Spot> = Vec::new();
        for s in self.spots.iter().chain(&self.how).filter(|s| s.kind != Kind::Question && !taken(s)) {
            if out.iter().all(|o| o.id != s.id) {
                out.push(s);
            }
        }
        out
    }

    /// "Does key agreement exist in Minicrypt?": what holds in that world.
    fn take_world(&mut self) -> Vec<String> {
        let Some(i) = self.spots.iter().position(|s| {
            s.kind == Kind::World && says_last(&self.lower[..s.start], &["in", "of", "inside"]) && !self.says(&["we"])
        }) else {
            return Vec::new();
        };
        let Some(profile) = self.kb.profiles().get(&self.spots[i].id) else { return Vec::new() };
        self.spots.remove(i);
        self.in_world = true;
        profile.hypotheses.clone()
    }

    fn read(&self, supposed: bool) -> Read {
        if self.says(&["world", "worlds", "impagliazzo", "impagliazzo's"])
            || self.spots.iter().any(|s| s.kind == Kind::World) && (supposed || self.says(&["we"]))
        {
            return Read { intent: Intent::Worlds, goals: Vec::new(), given: Vec::new() };
        }
        if self.says(&["barrier", "barriers", "obstacle", "obstacles", "why is it hard", "so hard"])
            && let Some(q) = self.open_question()
        {
            return Read::which(vec![format!("barrier(B, {q})")]);
        }
        if let Some(read) = self.statements() {
            return read;
        }
        if let Some(read) = self.about_kind() {
            return read;
        }
        // The question about classes, and not of the same name.
        let named = |s: &&Spot| s.kind != Kind::Question;
        let spots: Vec<&Spot> = self.spots.iter().filter(named).collect();
        match spots.as_slice() {
            [] => match self.spots.first() {
                Some(q) => Read::explain(&q.id),
                None if supposed => Read { intent: Intent::WhatIf, goals: Vec::new(), given: Vec::new() },
                None => Read::unknown(),
            },
            [x] => self.about_one(x, supposed),
            many => match (self.about_many(many), self.open_question()) {
                // "Can SNARGs be based on falsifiable assumptions?"
                (read, Some(q)) if read.intent == Intent::Unknown => Read::explain(&q),
                (read, _) => read,
            },
        }
    }

    /// "Which assumptions are broken by quantum computers?": those of a kind
    /// of which something is said.
    fn about_kind(&self) -> Option<Read> {
        let said = ["post_quantum_security", "falsifiability", "crs_model"];
        if !self.says(&["which", "what", "list"]) || !self.spots.iter().all(|s| said.contains(&s.id.as_str())) {
            return None;
        }
        if self.says(&["classes"]) {
            let closed = self.says(&["closed under complement", "closed under complementation"]);
            return closed.then(|| Read::which(vec!["complement(X, X)".into()]));
        }
        let kinds = [
            ("assumptions", "assumption"),
            ("problems", "assumption"),
            ("constructions", "construction"),
            ("schemes", "construction"),
            ("protocols", "protocol"),
        ];
        let (_, kind) = kinds.iter().find(|(word, _)| self.says(&[word]))?;
        let goal = if self.says(&QUANTUM) {
            match *kind {
                _ if self.asks_for_safe() => "pq_plausible(X)",
                "assumption" => "broken_by_quantum(X)",
                _ => "quantum_vulnerable(X)",
            }
        } else if self.says(&["falsifiable", "non-falsifiable"]) && *kind == "assumption" {
            if self.says(&["not", "non-falsifiable"]) { "non_falsifiable(X)" } else { "falsifiable(X)" }
        } else if self.says(&SETUP) && *kind == "construction" {
            return Some(Read::which(vec![format!("setup(X, {})", self.setup()), "kind(X, construction)".into()]));
        } else {
            return None;
        };
        Some(Read::which(vec![goal.into(), format!("kind(X, {kind})")]))
    }

    /// Whether the question about quantum computers is after what resists
    /// them: "are post-quantum", "are not broken by quantum computers".
    fn asks_for_safe(&self) -> bool {
        self.says(&QUANTUM_SAFE) != negated(&self.lower)
    }

    /// The sort of setup a question speaks of.
    fn setup(&self) -> &'static str {
        const NONE: [&str; 8] = [
            "transparent",
            "no trusted setup",
            "no setup",
            "without setup",
            "without a setup",
            "without trusted setup",
            "without a trusted setup",
            "without any trusted setup",
        ];
        if self.says(&NONE) || self.says(&["trusted"]) && negated(&self.lower) {
            "transparent"
        } else if self.says(&["universal"]) {
            "universal"
        } else if self.says(&["circuit-specific"]) {
            "circuit_specific"
        } else {
            "S"
        }
    }

    /// The open question that concerns everything named.
    fn open_question(&self) -> Option<String> {
        if let Some(q) = self.spots.iter().find(|s| s.kind == Kind::Question) {
            return Some(q.id.clone());
        }
        let concerns = |q: &str, x: &str| self.kb.holds(&atom("concerns", &[q, x]));
        self.kb
            .concepts()
            .iter()
            .filter(|c| c.kind == Kind::Question && !self.spots.is_empty())
            .find(|q| self.spots.iter().all(|s| concerns(&q.id, &s.id)))
            .map(|q| q.id.clone())
    }

    /// Questions about statements: "Is P = NP?", "Do one-way functions imply
    /// P ≠ NP?", "Does P = NP rule out one-way functions?".
    fn statements(&self) -> Option<Read> {
        let classes = |text: &str| !class_relations(self.kb, text).is_empty();
        let collapse = |text: &str| says(&text.to_ascii_lowercase(), &["collapse", "collapses"]);
        if let Some((at, end)) = find(&self.lower, &IMPLIES) {
            let (left, right) = (&self.text[..at], &self.text[end..]);
            if classes(left) || classes(right) || collapse(right) || denies(right) {
                let given = parse_statements(self.kb, left);
                if !given.is_empty() {
                    return Some(match self.goal(right) {
                        Some(goal) => Read::whether(goal).given(given),
                        None => Read { intent: Intent::WhatIf, goals: Vec::new(), given },
                    });
                }
            }
        }
        if let Some((at, end)) = find(&self.lower, &["rule out", "rules out", "exclude", "excludes", "kill", "kills"]) {
            let given = parse_statements(self.kb, &self.text[..at]);
            if let Some(goal) = self.goal(&self.text[end..])
                && !given.is_empty()
            {
                let goal = goal.strip_prefix("holds(").map(|x| format!("fails({x}")).unwrap_or(goal);
                return Some(Read::whether(goal).given(given));
            }
        }
        if classes(&self.text) {
            let from = self.says(&["follows from", "follow from", "consequence", "consequences", "happens", "changes"]);
            if from || self.says(&["what does", "what would", "what do"]) {
                let given = parse_statements(self.kb, &self.text);
                return Some(Read { intent: Intent::WhatIf, goals: Vec::new(), given });
            }
            return self.goal(&self.text).map(Read::whether);
        }
        (collapse(&self.text) && self.spots.iter().any(|s| s.id == "ph"))
            .then(|| self.goal(&self.text).map(Read::whether))
            .flatten()
    }

    /// The one thing a piece of text states.
    fn goal(&self, text: &str) -> Option<String> {
        if let Some(r) = class_relations(self.kb, text).first() {
            return Some(match r {
                Relation::Equal(a, b) => format!("equal({a}, {b})"),
                Relation::Subset(a, b) => format!("subset({a}, {b})"),
                Relation::NotSubset(a, b) => format!("not_subset({a}, {b})"),
            });
        }
        let lower = text.to_ascii_lowercase();
        let found = spots(self.kb, text, &lower);
        if says(&lower, &["collapse", "collapses"]) && found.iter().any(|s| s.id == "ph") {
            // It collapses to what is named, or else to its second level.
            let to = found.iter().find(|s| s.kind == Kind::Class && s.id != "ph");
            return Some(format!("subset(ph, {})", to.map_or("sigma2", |s| &s.id)));
        }
        let x = found.iter().find(|s| s.is_source())?;
        Some(format!("{}({})", if denies(text) { "fails" } else { "holds" }, x.id))
    }

    // ------------------------------------------------------- one concept

    fn about_one(&self, x: &Spot, supposed: bool) -> Read {
        let id = &x.id;
        let (before, after) = (&self.lower[..x.start], &self.lower[x.end..]);
        // "Which SNARKs …": the constructions that are one.
        let which = self.asks_which(x);
        // "Does Groth16 give coffee?" does not ask what Groth16 is.
        let explain = || {
            let others =
                self.lower[..x.start].split_whitespace().count() + self.lower[x.end..].split_whitespace().count();
            let asked = ["what", "who", "how", "why", "which", "define", "explain", "describe", "tell me", "about"];
            if self.says(&asked) || others <= 1 { Read::explain(id) } else { Read::unknown() }
        };

        if self.says(&["open question", "open questions", "open problem", "open problems"]) {
            return Read::which(vec![format!("concerns(Q, {id})")]);
        }
        if self.says(&QUANTUM) {
            const IN_PLACE_OF: [&str; 4] = ["replace", "replaces", "stand in for", "stands in for"];
            if says(after, &IN_PLACE_OF) && !says(before, &IN_PLACE_OF) {
                return Read::which(vec![format!("pq_alternative(Y, {id})")]);
            }
            if self.says(&IN_PLACE_OF)
                || self.says(&["alternative", "alternatives", "replacement", "instead", "substitute"])
            {
                return Read::which(vec![format!("pq_alternative({id}, Y)")]);
            }
            // Whether a primitive is safe depends on the construction.
            if which || x.kind == Kind::Primitive {
                let what = if self.asks_for_safe() { "pq_plausible(C)" } else { "quantum_vulnerable(C)" };
                return Read::which(vec![format!("achieves(C, {id})"), what.into()]);
            }
            return Read::whether(if self.asks_for_safe() {
                format!("pq_plausible({id})")
            } else if x.is_scheme() {
                format!("quantum_vulnerable({id})")
            } else {
                format!("broken_by_quantum({id})")
            });
        }
        let families =
            [("lattice*", "lattice"), ("pairing*", "pairing"), ("hash-based", "hash"), ("code-based", "code")];
        if which && let Some((_, tag)) = families.iter().find(|(word, _)| self.says(&[word])) {
            return Read::which(vec![format!("achieves(C, {id})"), format!("tagged(C, {tag})")]);
        }
        if self.says(&SETUP) {
            let kind = self.setup();
            if x.kind == Kind::Primitive {
                return Read::which(vec![format!("achieves(C, {id})"), format!("setup(C, {kind})")]);
            }
            if x.is_scheme() {
                return if self.says(&["transparent"]) {
                    Read::whether(format!("setup({id}, transparent)"))
                } else {
                    Read::which(vec![format!("setup({id}, S)")])
                };
            }
        }
        if self.says(&["falsifiable"]) && x.kind == Kind::Assumption {
            return Read::whether(format!("falsifiable({id})"));
        }
        if x.kind == Kind::Class && self.says(&["closed under"]) {
            if self.says(&["complement", "complements", "complementation"]) {
                // NP is, if and only if it is equal to coNP.
                let sym = |s: &str| Term::sym(s);
                let other = self.kb.theory().facts().iter().find_map(|f| match f.atom.args() {
                    [a, b] if f.atom.functor() == Some(("complement", 2)) && a != b => {
                        (*a == sym(id)).then_some(b).or((*b == sym(id)).then_some(a))
                    }
                    _ => None,
                });
                return Read::whether(match other {
                    Some(co) => format!("equal({id}, {})", co.pretty()),
                    None => format!("complement({id}, {id})"),
                });
            }
            if self.says(&["reductions", "reduction"]) {
                return Read::whether(format!("closed_under_reductions({id})"));
            }
        }
        let checked = [
            "formalis*",
            "formaliz*",
            "mechanis*",
            "mechaniz*",
            "machine-checked",
            "proof assistant",
            "verified",
            "formal verification",
            "formal proof",
            "formal proofs",
        ];
        if self.says(&checked) {
            return Read::which(vec![if x.kind == Kind::Tool {
                format!("formalized(X, {id})")
            } else {
                format!("formalized({id}, T)")
            }]);
        }
        let open = self.says(&["what", "which", "how", "where", "who"]);
        let not = negated(&self.lower);
        let gives =
            ["give", "gives", "yield", "yields", "imply", "implies", "get", "build", "follow", "follows", "achieve"];
        let takes = [
            "rely", "relies", "rest", "rests", "based", "depend", "depends", "need", "needs", "require", "requires",
            "assume", "assumes", "under", "use", "uses", "using",
        ];
        let assumptions = ["assumption", "assumptions"];

        if x.is_scheme() {
            let names_model = self.says(&["model", "models", "proven", "proved", "prove"]);
            // "What uses KZG?", not "What does KZG use?".
            let used = says(before, &takes) || says(before, &["build on", "built on", "built from", "builds on"]);
            if open && used && !says(after, &takes) && !says(before, &assumptions) {
                return Read::which(vec![format!("depends_on(C, {id})")]);
            }
            if names_model || self.says(&["secure", "sound", "security"]) {
                // The model of its proof, or else the assumptions, whichever
                // is on record.
                let in_model = |t: &Term| t.args().first() == Some(&Term::sym(id));
                return Read::which(vec![if names_model || self.kb.base().facts_of("proved_in", 2).any(in_model) {
                    format!("proved_in({id}, M)")
                } else {
                    format!("relies_on({id}, A)")
                }]);
            }
            if self.says(&[
                "use",
                "uses",
                "built",
                "component",
                "components",
                "made of",
                "building blocks",
                "ingredients",
            ]) {
                return Read::which(vec![format!("depends_on({id}, D)")]);
            }
            if self.says(&takes) || self.says(&assumptions) {
                return Read::which(vec![format!("relies_on({id}, A)")]);
            }
            if open && (self.says(&gives) || self.says(&["provide", "provides", "good for", "used for"])) {
                return Read::which(vec![format!("achieves({id}, P)")]);
            }
            return explain();
        }
        let same = open && self.says(&["equivalent", "equal", "the same as"]);
        if same && not {
            // Nothing is on record about what is not.
            return Read::unknown();
        }
        if x.kind == Kind::Notion {
            let implies = if not { "notion_separated" } else { "notion_implies" };
            if same {
                return Read::which(vec![format!("notion_equivalent({id}, N)")]);
            }
            if open && (says(after, &["imply", "give", "yield", "implies"]) || says(before, &["from", "weaker than"])) {
                return Read::which(vec![format!("{implies}({id}, N)")]);
            }
            if says(before, &["imply", "implies", "give", "gives", "yield", "yields", "stronger than"]) && open {
                return Read::which(vec![format!("{implies}(N, {id})")]);
            }
            return explain();
        }
        if x.kind == Kind::Class {
            let within = if not { "not_subset" } else { "subset" };
            if same {
                return Read::which(vec![format!("equal({id}, X)")]);
            }
            if open && !not && self.says(&["complete"]) {
                return Read::which(vec![format!("complete(X, {id})")]);
            }
            if open && !not && says(before, &["problem", "problems", "languages"]) {
                return Read::which(vec![format!("member(X, {id})")]);
            }
            if says(before, &["contain", "contains", "include", "includes", "above"]) && open {
                return Read::which(vec![format!("{within}({id}, X)")]);
            }
            if open
                && (says(after, &["contain", "include"]) || says(before, &["in", "inside", "below", "contained in"]))
            {
                return Read::which(vec![format!("{within}(X, {id})")]);
            }
            return explain();
        }
        if x.kind == Kind::Problem && open && !not {
            if self.says(&["complete"]) {
                return Read::which(vec![format!("complete({id}, X)")]);
            }
            if self.says(&["class", "classes", "contains", "contain"]) {
                return Read::which(vec![format!("member({id}, X)")]);
            }
        }
        if !x.is_source() {
            return explain();
        }

        // Primitives, assumptions and models.
        if x.kind == Kind::Model && open && self.says(&["secure", "security", "proven", "proved", "proof", "proofs"]) {
            let model = if id == "random_oracle" { "rom" } else { id };
            return Read::which(vec![format!("proved_in(C, {model})")]);
        }
        let black_box = self.black_box();
        let implies = if black_box { "implies_bb" } else { "implies" };
        if which && x.kind == Kind::Primitive {
            return Read::which(vec![format!("achieves(C, {id})")]);
        }
        let schemes = [
            "construction",
            "constructions",
            "scheme",
            "schemes",
            "protocol",
            "protocols",
            "system",
            "systems",
            "candidate",
        ];
        let instances =
            ["instance", "instances", "example", "examples", "instantiations", "implementations", "candidates"];
        let kind = |v: &str| {
            let nouns = [
                ("assumption", "assumption"),
                ("assumptions", "assumption"),
                ("problem", "assumption"),
                ("problems", "assumption"),
                ("primitive", "primitive"),
                ("primitives", "primitive"),
            ];
            nouns.iter().find(|(n, _)| says(before, &[n])).map(|(_, k)| format!("kind({v}, {k})"))
        };
        // "… no black-box construction of key agreement"
        let of = says_last(before, &["of"]) && says(before, &["construction", "constructions"]);
        let consequence = says(after, &gives)
            || says(before, &["from", "follows from", "follow from", "consequence", "consequences", "with", "given"])
            || says(before, &takes);
        let source = says(before, &gives)
            || says(
                before,
                &["construct", "obtain", "suffices for", "suffice for", "enough for", "make", "constructions of"],
            )
            || says(
                after,
                &["from", "based on", "constructed", "built", "come from", "require", "need", "rest on", "rely on"],
            );
        if open && not {
            // "What cannot be built from one-way functions?" That nothing is
            // known says little; that nothing can be is a theorem.
            let goal = match (consequence && !of, source || of) {
                (true, _) => format!("bb_separated({id}, Y)"),
                (_, true) => format!("bb_separated(Y, {id})"),
                _ => return explain(),
            };
            return Read::which([goal].into_iter().chain(kind("Y")).collect());
        }
        // Of an assumption, the constructions that rely on it are on record.
        let relies = ["rely", "relies", "rest", "rests", "depend", "depends"];
        if open && x.kind == Kind::Assumption && says(before, &relies) && kind("Y").is_none() {
            return Read::which(vec![format!("relies_on(C, {id})")]);
        }
        if open && says(before, &schemes) || self.says(&instances) {
            let from = says(before, &takes) || says(before, &["from", "build on", "built on"]);
            return Read::which(vec![if x.kind == Kind::Primitive && !from {
                format!("achieves(C, {id})")
            } else if x.kind == Kind::Primitive {
                format!("depends_on(C, {id})")
            } else {
                format!("relies_on(C, {id})")
            }]);
        }
        if same {
            return Read::which([format!("equivalent({id}, Y)")].into_iter().chain(kind("Y")).collect());
        }
        if open && says_last(before, &["for", "behind"]) && !says(after, &gives) {
            return Read::which([format!("{implies}(Y, {id})")].into_iter().chain(kind("Y")).collect());
        }
        if open && consequence && !says(before, &["how"]) {
            return Read::which([format!("{implies}({id}, Y)")].into_iter().chain(kind("Y")).collect());
        }
        if open && source {
            return Read::which([format!("{implies}(Y, {id})")].into_iter().chain(kind("Y")).collect());
        }
        if self.says(&["broken", "easy", "fail", "fails", "insecure", "false"]) && !open {
            return Read::whether(format!("fails({id})"));
        }
        let exists = [
            "exist",
            "exists",
            "hard",
            "hold",
            "holds",
            "true",
            "secure",
            "possible",
            "can we",
            "is there",
            "are there",
            "do we have",
        ];
        if !open && (supposed || self.says(&exists)) || self.says(&["exist", "exists"]) && !self.says(&["what", "how"])
        {
            return Read::whether(format!("{}({id})", if not { "fails" } else { "holds" }));
        }
        explain()
    }

    /// "Which SNARKs …", "what polynomial commitments …": a list is wanted.
    fn asks_which(&self, x: &Spot) -> bool {
        if x.kind != Kind::Primitive {
            return false;
        }
        let before = self.lower[..x.start].trim().trim_end_matches(['(', '"', '“']);
        let words: Vec<&str> = before.split_whitespace().collect();
        let asks = |w: &&str| ["which", "what", "list", "all"].contains(w);
        words.first().is_some_and(|w| asks(w) || *w == "in" && words.get(1).is_some_and(asks))
            && words.len() <= 4
            && !says(
                before,
                &["is", "are", "does", "do", "can", "a", "an", "from", "assumptions", "imply", "give", "yield"],
            )
            && !says(before, &["implies", "gives", "yields", "primitives", "problems", "the"])
    }

    // -------------------------------------------------- two concepts or more

    fn about_many(&self, spots: &[&Spot]) -> Read {
        let first = spots[0];
        let gap = |i: usize| &self.lower[spots[i - 1].end..spots[i].start];
        let tail = &self.lower[spots[spots.len() - 1].end..];
        if says(tail, &["equivalent", "the same", "equal", "coincide", "related"]) && !says(tail, &["related to"]) {
            return self.same(first, spots[1]);
        }
        if self.says(&["separated", "separation", "separations"]) {
            return self.apart(first, spots[1]);
        }
        let needed = says(&self.lower[..first.start], &["need", "require", "necessary"]);
        let said = (1..spots.len())
            .find_map(|i| pivot(gap(i)).map(|p| (p, i)))
            .or_else(|| (needed && says(gap(1), &["for", "to build", "to get"])).then_some((Pivot::From, 1)));
        let (pivot, at) = said.unwrap_or((Pivot::Gives, spots.len() - 1));
        if said.is_none() {
            // "Is PLONK better than Groth16?" and "both hiding and binding"
            // say nothing that Kurt knows about.
            let (a, b) = (spots[at - 1], spots[at]);
            let listed = says_first(gap(at), &["and", "or", ","]);
            let alike = |k: fn(&Spot) -> bool| k(a) && k(b);
            let compares = self.says(&["between", "vs", "versus", "compare", "compared", "relate", "related"]);
            if alike(Spot::is_scheme) || !compares && (listed || alike(|s| s.kind == Kind::Notion)) {
                return Read::unknown();
            }
        }
        let (left, right) = spots.split_at(at);
        if self.asks_which(first) && negated(gap(at)) {
            // Those that do not are not on record.
            return Read::unknown();
        }
        if self.asks_which(first) {
            // "Which SNARKs rely on the discrete logarithm?"
            let x = right[0];
            let condition = match x.kind {
                _ if x.id == "worst_case_lattice" => "tagged(C, lattice)".into(),
                _ if x.id == "bilinear_map" => "tagged(C, pairing)".into(),
                Kind::Assumption => format!("relies_on(C, {})", x.id),
                Kind::Model => format!("proved_in(C, {})", x.id),
                Kind::Construction | Kind::Protocol | Kind::Primitive => format!("depends_on(C, {})", x.id),
                _ => return self.gives(first, x, pivot),
            };
            return Read::which(vec![format!("achieves(C, {})", first.id), condition]);
        }
        match pivot {
            Pivot::Same => self.same(first, right[0]),
            Pivot::Apart => self.apart(first, right[0]),
            Pivot::Gives => self.sources(left, right[0], pivot),
            Pivot::From => self.sources(right, left[0], pivot),
            Pivot::Needs => self.needs(first, right[0]),
        }
    }

    /// Whether what is named together gives `to`.
    fn sources(&self, from: &[&Spot], to: &Spot, pivot: Pivot) -> Read {
        let usable: Vec<&&Spot> = from.iter().filter(|s| s.is_source() && s.id != to.id).collect();
        let joined = self.says(&["plus", "and", "together", "combined", "+", "with", "both"]);
        if usable.len() >= 2 && joined && to.is_source() {
            let given = usable.iter().map(|s| format!("holds({})", s.id)).collect();
            return Read::whether(format!("holds({})", to.id)).given(given);
        }
        self.gives(from[0], to, pivot)
    }

    /// Whether `a` gives `b`, in the sense their kinds allow.
    fn gives(&self, a: &Spot, b: &Spot, pivot: Pivot) -> Read {
        let (x, y) = (a.id.as_str(), b.id.as_str());
        // "Is there provably no …?" asks for the separation itself.
        let apart =
            self.says(&["provably no", "provably not", "provably cannot"]) || self.black_box() && negated(&self.lower);
        if apart && (a.kind == Kind::Notion && b.kind == Kind::Notion || a.is_source() && b.is_source()) {
            let predicate = if a.kind == Kind::Notion { "notion_separated" } else { "bb_separated" };
            return Read::whether(format!("{predicate}({x}, {y})"));
        }
        let implies = if self.black_box() { "implies_bb" } else { "implies" };
        Read::whether(match (a.kind, b.kind) {
            (_, Kind::Tool) => format!("formalized({x}, {y})"),
            (Kind::Notion, Kind::Notion) => format!("notion_implies({x}, {y})"),
            (Kind::Class, Kind::Class) => format!("subset({x}, {y})"),
            (Kind::Problem, Kind::Class) if self.says(&["complete", "hard"]) => format!("complete({x}, {y})"),
            (Kind::Problem, Kind::Class) => format!("member({x}, {y})"),
            (Kind::Construction | Kind::Protocol, Kind::Primitive | Kind::Notion) if pivot == Pivot::Gives => {
                format!("achieves({x}, {})", self.primitive(b))
            }
            (Kind::Construction | Kind::Protocol, _) if pivot == Pivot::Gives => return self.needs(a, b),
            (_, Kind::Construction | Kind::Protocol) => return self.needs(b, a),
            (Kind::Construction | Kind::Protocol, _) => return self.needs(b, a),
            // "Do SNARKs exist in the random oracle model?" asks what an
            // oracle gives; for the other models there are constructions.
            (Kind::Primitive, Kind::Model) => match self.primitive(b).as_str() {
                "random_oracle" => format!("{implies}(random_oracle, {x})"),
                model => return Read::which(vec![format!("achieves(C, {x})"), format!("proved_in(C, {model})")]),
            },
            _ => {
                let (from, to) = (self.primitive(a), self.primitive(b));
                let kind = |id: &str| self.kb.concept(id).map(|c| c.kind);
                let source = matches!(kind(&from), Some(Kind::Primitive | Kind::Assumption | Kind::Model));
                // Nothing yields a technique, a tool or a model.
                if !source || !matches!(kind(&to), Some(Kind::Primitive | Kind::Assumption)) {
                    return Read::unknown();
                }
                format!("{implies}({from}, {to})")
            }
        })
    }

    /// Whether `a` rests on `b`.
    fn needs(&self, a: &Spot, b: &Spot) -> Read {
        let (x, y) = (a.id.as_str(), b.id.as_str());
        Read::whether(match (a.kind, b.kind) {
            (Kind::Construction | Kind::Protocol, Kind::Assumption) => format!("relies_on({x}, {y})"),
            (Kind::Construction | Kind::Protocol, Kind::Model) => {
                format!("proved_in({x}, {})", if y == "random_oracle" { "rom" } else { y })
            }
            (Kind::Construction | Kind::Protocol, Kind::Tool) => format!("formalized({x}, {y})"),
            (Kind::Construction | Kind::Protocol, Kind::Notion) => format!("achieves({x}, {})", self.primitive(b)),
            (Kind::Construction | Kind::Protocol, _) => format!("depends_on({x}, {y})"),
            (_, Kind::Model) => return Read::unknown(),
            // What cannot do without something yields it.
            _ => return self.gives(a, b, Pivot::Gives),
        })
    }

    fn same(&self, a: &Spot, b: &Spot) -> Read {
        let (x, y) = (&a.id, &b.id);
        Read::whether(match (a.kind, b.kind) {
            (Kind::Class, Kind::Class) => format!("equal({x}, {y})"),
            (Kind::Notion, Kind::Notion) => format!("notion_equivalent({x}, {y})"),
            _ => format!("equivalent({}, {})", self.primitive(a), self.primitive(b)),
        })
    }

    /// A separation goes one way: the one that is known, if any is.
    fn apart(&self, a: &Spot, b: &Spot) -> Read {
        let predicate = match (a.kind, b.kind) {
            (Kind::Class, Kind::Class) => "not_subset",
            (Kind::Notion, Kind::Notion) => "notion_separated",
            _ => "bb_separated",
        };
        let (x, y) = (self.primitive(a), self.primitive(b));
        let there = self.kb.holds(&atom(predicate, &[&x, &y]));
        let back = self.kb.holds(&atom(predicate, &[&y, &x]));
        Read::whether(if back && !there { format!("{predicate}({y}, {x})") } else { format!("{predicate}({x}, {y})") })
    }

    /// The primitive a security notion makes: IND-CCA2 is CCA-secure
    /// encryption, collision resistance a collision-resistant hash function.
    fn primitive(&self, s: &Spot) -> String {
        let refined = self.kb.concepts().iter().find(|c| c.refines.as_ref().is_some_and(|r| r.notion == s.id));
        if let Some(c) = refined.filter(|_| s.kind == Kind::Notion) {
            return c.id.clone();
        }
        match s.id.as_str() {
            "ind_cpa" => "pke",
            "euf_cma" => "signature",
            "collision_resistance" => "crhf",
            "zero_knowledge" => "zk_np",
            "int_ctxt" => "ae",
            "hiding" | "binding" => "commitment",
            "pseudorandomness" => "prf",
            "rom" => "random_oracle",
            other => other,
        }
        .to_string()
    }

    fn black_box(&self) -> bool {
        self.says(&["black-box", "black box", "blackbox"])
    }
}

/// What the words between two concepts say about them.
fn pivot(gap: &str) -> Option<Pivot> {
    const SAME: [&str; 6] = ["equivalent", "the same as", "iff", "⇔", "<=>", "equal to"];
    const NEEDS: [&str; 14] = [
        "need",
        "needs",
        "require",
        "requires",
        "rely on",
        "relies on",
        "rest on",
        "rests on",
        "depend on",
        "depends on",
        "use",
        "uses",
        "assume",
        "assumes",
    ];
    const FROM: [&str; 19] = [
        "from",
        "based on",
        "using",
        "out of",
        "implied by",
        "weaker than",
        // Whoever solves the harder problem solves the other.
        "harder than",
        "as hard as",
        "no easier than",
        "with",
        "under",
        "necessary for",
        "needed for",
        "required for",
        "relying on",
        "assuming",
        "given",
        "by means of",
        "thanks to",
    ];
    const GIVES: [&str; 38] = [
        "imply",
        "implies",
        "yield",
        "yields",
        "give",
        "gives",
        "lead to",
        "leads to",
        "enable",
        "enables",
        "suffice for",
        "suffices for",
        "suffice to",
        "suffices to",
        "sufficient for",
        "enough for",
        "sufficient to",
        "enough to",
        "to build",
        "to construct",
        "to get",
        "build",
        "construct",
        "into",
        "entail",
        "entails",
        "stronger than",
        "easier than",
        "reduces to",
        "reduce to",
        "reducible to",
        "achieve",
        "achieves",
        "provide",
        "=>",
        "->",
        "⇒",
        "→",
    ];
    // "can be built from" speaks of a source, whatever else it says.
    if says(gap, &SAME) {
        Some(Pivot::Same)
    } else if says(gap, &["separated from"]) {
        Some(Pivot::Apart)
    } else if says(gap, &FROM) {
        Some(Pivot::From)
    } else if says(gap, &GIVES) {
        Some(Pivot::Gives)
    } else if says(gap, &NEEDS) {
        Some(Pivot::Needs)
    } else {
        None
    }
}

fn atom(predicate: &str, args: &[&str]) -> Term {
    Term::app(predicate, args.iter().map(|a| Term::sym(a)).collect())
}

/// Whether `text` holds one of the phrases as words of its own. A phrase
/// that ends in `*` may go on.
fn says(text: &str, phrases: &[&str]) -> bool {
    find(text, phrases).is_some()
}

/// Whether the text begins with one of the words.
fn says_first(text: &str, words: &[&str]) -> bool {
    text.split_whitespace().next().is_some_and(|w| words.contains(&w))
}

/// Whether the text ends in one of the words.
fn says_last(text: &str, words: &[&str]) -> bool {
    text.split_whitespace().next_back().is_some_and(|w| words.contains(&w))
}

/// Where the first of the phrases is said, as a range of bytes.
fn find(text: &str, phrases: &[&str]) -> Option<(usize, usize)> {
    let apart = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
    let one = |phrase: &&str| {
        let (word, goes_on) = phrase.strip_suffix('*').map_or((*phrase, false), |w| (w, true));
        let is_word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        text.match_indices(word).map(|(i, _)| (i, i + word.len())).find(|&(i, end)| {
            (!is_word(word.chars().next()) || apart(text[..i].chars().next_back()))
                && (goes_on || !is_word(word.chars().next_back()) || apart(text[end..].chars().next()))
        })
    };
    phrases.iter().filter_map(one).min_by_key(|&(i, end)| (i, std::cmp::Reverse(end)))
}

/// Whether a statement denies: "no one-way functions", "does not exist".
fn denies(text: &str) -> bool {
    says(
        &text.to_ascii_lowercase(),
        &[
            "no",
            "not",
            "don't",
            "doesn't",
            "cannot",
            "can't",
            "is easy",
            "are easy",
            "broken",
            "fail",
            "fails",
            "impossible",
        ],
    )
}

/// Whether a question asks for what is not so: "What cannot be built …?".
fn negated(text: &str) -> bool {
    const NOT: [&str; 13] = [
        "not",
        "no",
        "cannot",
        "can't",
        "don't",
        "doesn't",
        "isn't",
        "aren't",
        "never",
        "impossible",
        "separated from",
        "ruled out",
        "unable",
    ];
    says(&text.replace("whether or not", "whether"), &NOT)
}

fn looks_like_query(q: &str) -> bool {
    let t = q.trim_start_matches("?-").trim();
    t.contains('(') && t.ends_with([')', '.']) && t.chars().next().is_some_and(|c| c.is_ascii_lowercase())
}

/// "Is it known whether OWFs give PKE" asks whether they do.
fn without_preamble(q: &str) -> String {
    const PREAMBLES: [&str; 16] = [
        "is it known whether ",
        "is it known that ",
        "is it known if ",
        "do we know whether ",
        "do we know that ",
        "do we know if ",
        "is it open whether ",
        "is it open if ",
        "is it true that ",
        "is it the case that ",
        "is it possible that ",
        "can you tell me whether ",
        "can you tell me if ",
        "can you tell me ",
        "tell me whether ",
        "i wonder whether ",
    ];
    let lower = q.to_ascii_lowercase();
    let rest = PREAMBLES.iter().find(|p| lower.starts_with(**p)).map_or(q, |p| &q[p.len()..]);
    let lower = rest.to_ascii_lowercase();
    match lower.find(" if and only if ") {
        Some(i) => format!("{} iff {}", &rest[..i], &rest[i + " if and only if ".len()..]),
        None => rest.to_string(),
    }
}

fn split_hypotheses(kb: &KnowledgeBase, q: &str) -> (Vec<String>, String) {
    const OPENERS: [&str; 9] =
        ["if ", "assume ", "assuming ", "suppose ", "supposing ", "given that ", "given ", "when ", "under "];
    let mut hyps = Vec::new();
    let mut main = Vec::new();
    for part in q.split([',', ';', '?']) {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        let lower = p.to_ascii_lowercase();
        let mut rest = None;
        for o in OPENERS {
            if let Some(i) = lower.find(o)
                && (i == 0 || lower[..i].ends_with(' '))
            {
                // "Is Groth16 secure under q-DLOG?" asks about Groth16, and
                // "closed under complement" assumes nothing.
                let scheme = |s: &Spot| s.is_scheme();
                if o == "under "
                    && (says_last(&lower[..i], &["closed"]) || spots(kb, &p[..i], &lower[..i]).iter().any(scheme))
                {
                    continue;
                }
                // Everything after the opener is a hypothesis; "then" ends it.
                let tail = &p[i + o.len()..];
                let (h, m) = match tail.to_ascii_lowercase().find(" then ") {
                    Some(j) => (tail[..j].to_string(), tail[j + 6..].to_string()),
                    None => (tail.to_string(), String::new()),
                };
                if i > 0 {
                    main.push(p[..i].to_string());
                }
                hyps.push(h);
                rest = Some(m);
                break;
            }
        }
        match rest {
            Some(m) if !m.trim().is_empty() => main.push(m),
            Some(_) => {}
            None => main.push(p.to_string()),
        }
    }
    (hyps, main.join(", "))
}

// ------------------------------------------------------------- hypotheses

/// Reads what someone assumes, one statement or several, separated by commas
/// or semicolons: words such as "P = NP" or "iO and one-way functions
/// exist", and atoms such as `subset(np, p)` as they are. The error is the
/// part that says nothing Kurt knows of.
pub fn read_assumptions(kb: &KnowledgeBase, text: &str) -> Result<Vec<Term>, String> {
    let text = normalize(text);
    let mut parts = vec![String::new()];
    let mut depth = 0i32;
    for c in text.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        if c == ';' || (c == ',' && depth <= 0) {
            parts.push(String::new());
        } else if let Some(p) = parts.last_mut() {
            p.push(c);
        }
    }
    let mut out: Vec<Term> = Vec::new();
    for part in parts.iter().map(|p| p.trim()).filter(|p| !p.is_empty()) {
        let atoms = if looks_like_query(part) { vec![part.to_string()] } else { parse_statements(kb, part) };
        let read = crate::reason::parse_hypotheses(&atoms).ok().filter(|t| !t.is_empty());
        for t in read.ok_or_else(|| part.to_string())? {
            if !out.contains(&t) {
                out.push(t);
            }
        }
    }
    Ok(out)
}

/// Parses statements such as "P = NP", "NP ⊆ BPP", "OWFs exist",
/// "key agreement does not exist", "LWE is hard" into hypotheses. Several
/// statements may be joined by "and" or "but".
fn parse_statements(kb: &KnowledgeBase, clause: &str) -> Vec<String> {
    let mut out: Vec<Term> = Vec::new();
    for rel in class_relations(kb, clause) {
        match &rel {
            Relation::Equal(a, b) => out.extend([atom("subset", &[a, b]), atom("subset", &[b, a])]),
            Relation::Subset(a, b) => out.push(atom("subset", &[a, b])),
            Relation::NotSubset(a, b) => out.push(atom("not_subset", &[a, b])),
        }
    }
    if !out.is_empty() {
        // P = NP assumes one inclusion; the other is known.
        if out.iter().any(|t| !kb.holds(t)) {
            out.retain(|t| !kb.holds(t));
        }
        return out.iter().map(Term::pretty).collect();
    }
    let mut out = Vec::new();
    let lower = clause.to_ascii_lowercase();
    if says(&lower, &["quantum"]) {
        out.push("quantum_adversary".into());
    }
    for piece in split_conjunction(clause) {
        let lower = piece.to_ascii_lowercase();
        let predicate = if denies(&piece) { "fails" } else { "holds" };
        for s in spots(kb, &piece, &lower).iter().filter(|s| s.is_source()) {
            let h = format!("{predicate}({})", s.id);
            if !out.contains(&h) {
                out.push(h);
            }
        }
    }
    out
}

fn split_conjunction(s: &str) -> Vec<String> {
    let mut parts = vec![s.to_string()];
    for sep in [" and ", " but ", " while ", " plus "] {
        parts = parts
            .iter()
            .flat_map(|p| {
                let lower = p.to_ascii_lowercase();
                let mut out = Vec::new();
                let mut last = 0;
                while let Some(i) = lower[last..].find(sep) {
                    out.push(p[last..last + i].to_string());
                    last += i + sep.len();
                }
                out.push(p[last..].to_string());
                out
            })
            .collect();
    }
    parts
}

// ---------------------------------------------------------- what is named

/// Short names that mean one thing in a question, where in a paper they could
/// mean many.
const SHORT: [(&str, &str); 28] = [
    ("signature", "signature"),
    ("signatures", "signature"),
    ("commitment", "commitment"),
    ("commitments", "commitment"),
    ("hash function", "crhf"),
    ("hash functions", "crhf"),
    ("hashing", "crhf"),
    ("discrete log", "dl"),
    ("discrete logs", "dl"),
    ("discrete logarithms", "dl"),
    ("pairing", "bilinear_map"),
    ("pairings", "bilinear_map"),
    ("lattice problems", "worst_case_lattice"),
    ("lattices", "worst_case_lattice"),
    ("obfuscation", "io"),
    ("rsa", "rsa"),
    ("zkstark", "stark"),
    ("zkstarks", "stark"),
    ("folding", "folding_scheme"),
    ("public-key cryptography", "pke"),
    ("private-key cryptography", "ske"),
    ("secret-key cryptography", "ske"),
    ("symmetric cryptography", "ske"),
    ("average-case hardness", "distnp_hard"),
    ("two-party computation", "mpc"),
    ("stream cipher", "prg"),
    ("stream ciphers", "prg"),
    ("chosen-ciphertext security", "ind_cca2"),
];

/// The concepts a question is about, in order.
fn spots(kb: &KnowledgeBase, text: &str, lower: &str) -> Vec<Spot> {
    named(kb, text, lower).0
}

/// The concepts named in a question, in order: what it is about, and what
/// only says how.
fn named(kb: &KnowledgeBase, text: &str, lower: &str) -> (Vec<Spot>, Vec<Spot>) {
    let mut out: Vec<Spot> = Vec::new();
    let add = |out: &mut Vec<Spot>, id: &str, start: usize, end: usize| {
        let free = out.iter().all(|s| end <= s.start || s.end <= start);
        if let Some(c) = kb.concept(id).filter(|_| free) {
            out.push(Spot { id: id.to_string(), kind: c.kind, start, end });
        }
    };
    for m in kb.lexicon().find_normalized(text) {
        add(&mut out, &m.concept, m.start, m.end);
    }
    // A capital letter of its own is a class in a question.
    for (start, tok) in tokens(text) {
        if let Some(id) = single_letter_class(&tok) {
            add(&mut out, id, start, start + tok.len());
        }
    }
    for (word, id) in SHORT {
        if let Some((start, end)) = find(lower, &[word]) {
            add(&mut out, id, start, end);
        }
    }
    // "Schnorr" is enough for "Schnorr identification and signatures".
    for (start, tok) in tokens(text) {
        // Not "Naor" for "Naor-Yung".
        if tok.len() < 4 || !tok.starts_with(char::is_uppercase) || text[start + tok.len()..].starts_with('-') {
            continue;
        }
        let own_name = |c: &&crate::Concept| matches!(c.kind, Kind::Construction | Kind::Protocol | Kind::Tool);
        let first = |c: &&crate::Concept| c.name.split(' ').next().is_some_and(|w| w.eq_ignore_ascii_case(&tok));
        let mut like = kb.concepts().iter().filter(first);
        if let (Some(c), None) = (like.next(), like.next())
            && (out.is_empty() || own_name(&c))
        {
            add(&mut out, &c.id, start, start + tok.len());
        }
    }
    // "in a black-box way", "post-quantum SNARKs", "a tight reduction", "a
    // trusted setup" say how.
    let says_how = |s: &Spot| {
        ["black_box_separation", "post_quantum_security", "tightness", "adaptive_security"].contains(&s.id.as_str())
            || s.id == "crs_model" && lower[s.start..s.end].contains("setup")
    };
    let mut how = Vec::new();
    if !out.iter().all(says_how) {
        (how, out) = out.into_iter().partition(says_how);
    }
    out.sort_by_key(|s| s.start);

    let notions = out.iter().filter(|s| s.kind == Kind::Notion).count();
    if notions >= 2 {
        // "Does IND-CPA security of encryption give IND-CCA2?" compares notions.
        out.retain(|s| s.kind != Kind::Primitive);
        return (out, how);
    }
    // "IND-CCA2 secure public-key encryption" names one thing.
    let mut i = 0;
    while i + 1 < out.len() {
        let filler = ["secure", "security", "with", "of", "for", "a", "an", "the", "sound", "scheme", "schemes"];
        let gap = lower[out[i].end..out[i + 1].start].split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty());
        let close = gap.into_iter().all(|w| filler.contains(&w));
        let (notion, primitive) = match (out[i].kind, out[i + 1].kind) {
            (Kind::Notion, Kind::Primitive) if close => (&out[i], &out[i + 1]),
            (Kind::Primitive, Kind::Notion) if close => (&out[i + 1], &out[i]),
            _ => {
                i += 1;
                continue;
            }
        };
        let refined = kb
            .concepts()
            .iter()
            .find(|c| c.refines.as_ref().is_some_and(|r| r.notion == notion.id && r.base == primitive.id));
        let id = refined.map_or_else(|| primitive.id.clone(), |c| c.id.clone());
        out[i] = Spot { id, kind: Kind::Primitive, start: out[i].start, end: out[i + 1].end };
        out.remove(i + 1);
    }
    (out, how)
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Relation {
    Equal(String, String),
    Subset(String, String),
    NotSubset(String, String),
}

fn single_letter_class(tok: &str) -> Option<&'static str> {
    match tok {
        "P" => Some("p"),
        "L" => Some("l"),
        "E" => Some("e_class"),
        "R" => Some("r_class"),
        _ => None,
    }
}

fn class_token(kb: &KnowledgeBase, tok: &str) -> Option<String> {
    if let Some(id) = single_letter_class(tok) {
        return Some(id.to_string());
    }
    let classes = kb.concepts().iter().filter(|c| c.kind == Kind::Class);
    let named = |c: &&crate::Concept| {
        c.name == tok || c.acronyms.iter().any(|a| a == tok) || c.id == tok.to_lowercase() && tok.len() > 2
    };
    classes.into_iter().find(named).map(|c| c.id.clone())
}

/// The words and relation signs of a text, with their places.
fn tokens(text: &str) -> Vec<(usize, String)> {
    let mut out: Vec<(usize, String)> = Vec::new();
    let mut open = false;
    let ops = ['⊆', '⊂', '⊊', '⊄', '⊈', '=', '≠'];
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if c.is_alphanumeric() || matches!(c, '/' | '#' | '*' | '^' | '_' | '₂' | 'ᵖ' | '⁰' | '¹') {
            if let Some((_, word)) = out.last_mut().filter(|_| open) {
                word.push(c);
            } else {
                out.push((i, c.to_string()));
                open = true;
            }
            continue;
        }
        open = false;
        if c == '!' && chars.peek().is_some_and(|(_, d)| *d == '=') {
            chars.next();
            out.push((i, "≠".into()));
        } else if ops.contains(&c) {
            out.push((i, c.to_string()));
        }
    }
    out
}

/// Finds "A op B" with complexity classes A, B.
fn class_relations(kb: &KnowledgeBase, text: &str) -> Vec<Relation> {
    let toks: Vec<String> = tokens(text).into_iter().map(|(_, t)| t).collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        let Some(a) = class_token(kb, &toks[i]) else {
            i += 1;
            continue;
        };
        // Operator: one to four tokens.
        let mut j = i + 1;
        let mut op = String::new();
        while j < toks.len() && j <= i + 5 && class_token(kb, &toks[j]).is_none() {
            op.push_str(&toks[j].to_lowercase());
            op.push(' ');
            j += 1;
        }
        let Some(b) = toks.get(j).and_then(|t| class_token(kb, t)) else {
            i += 1;
            continue;
        };
        let after = toks.get(j + 1).map(|t| t.to_lowercase()).unwrap_or_default();
        let rel = match op.trim() {
            "=" | "==" | "equals" | "equal" | "equal to" | "is equal to" | "the same as" | "is" => {
                Some(Relation::Equal(a, b))
            }
            "and" if ["equal", "same", "coincide"].contains(&after.as_str()) || after == "the" => {
                Some(Relation::Equal(a, b))
            }
            "⊆" | "⊂" | "⊊" | "in" | "is in" | "subset" | "subset of" | "a subset of" | "is a subset of"
            | "contained in" | "is contained in" | "are in" | "lies in" | "lie in" | "inside" | "part of"
            | "included in" => Some(Relation::Subset(a, b)),
            "contain" | "contains" | "include" | "includes" => Some(Relation::Subset(b, a)),
            "⊄" | "⊈" | "not in" | "is not in" | "not contained in" | "is not contained in" | "outside" => {
                Some(Relation::NotSubset(a, b))
            }
            "≠" | "!=" | "differs from" | "differ from" | "different from" | "is not" | "not equal to" => {
                // Pick the direction that is not already known to hold.
                if kb.holds(&atom("subset", &[&a, &b])) {
                    Some(Relation::NotSubset(b, a))
                } else {
                    Some(Relation::NotSubset(a, b))
                }
            }
            _ => None,
        };
        if let Some(r) = rel {
            out.push(r);
            i = j + 1;
        } else {
            i += 1;
        }
    }
    out
}

// --------------------------------------------------- the question in words

fn describe(kb: &KnowledgeBase, intent: &Intent, query: Option<&str>, hyps: &[String]) -> String {
    let mut s = match intent {
        Intent::Explain { of } if kb.concept(of).is_some_and(|c| c.kind == Kind::Question) => {
            format!("An open question: {}.", kb.display(&Term::sym(of)))
        }
        Intent::Explain { of } => {
            let (name, many) = noun(kb, &Term::sym(of));
            format!("What {} {name}?", if many { "are" } else { "is" })
        }
        Intent::Worlds => "Which of Impagliazzo's worlds remain possible?".into(),
        Intent::WhatIf => "What do the assumptions change?".into(),
        Intent::Query => "Kurt Logic query".into(),
        Intent::Unknown => "Not understood.".into(),
        Intent::Whether | Intent::Which => {
            let goals = query.and_then(|q| kurt_logic::parse_query(q).ok()).unwrap_or_default();
            question_of(kb, &goals)
        }
    };
    if !hyps.is_empty() {
        let said: Vec<String> =
            hyps.iter().map(|h| Term::parse(h).map_or_else(|_| h.clone(), |t| clause(kb, &t))).collect();
        s.push_str(&format!(" Assuming: {}.", said.join("; ")));
    }
    s
}

/// A query as a question in words, so that a reader can tell whether it is
/// the one that was meant.
pub(crate) fn question_of(kb: &KnowledgeBase, goals: &[Term]) -> String {
    let Some(goal) = goals.first() else { return String::new() };
    let args = goal.args();
    let name = goal.functor().map_or("", |(n, _)| n);
    let n = |i: usize| noun(kb, &args[i]).0;
    let open = |i: usize| args.get(i).is_some_and(|a| matches!(a, Term::Var(_)));
    let many = |i: usize| noun(kb, &args[i]).1;
    let does = |i: usize| if many(i) { "do" } else { "does" };
    let is = |i: usize| if many(i) { "are" } else { "is" };
    if let [Term::Var(_), of] = args
        && name == "achieves"
        && let Some(more) = goals.get(1)
    {
        // "Which SNARKs rely on discrete logarithm?"
        let (what, many) = noun(kb, of);
        let what = if many { what } else { format!("constructions of {what}") };
        let m = |i: usize| more.args().get(i).map(|a| noun(kb, a).0).unwrap_or_default();
        return match more.functor().map_or("", |(n, _)| n) {
            "relies_on" => format!("Which {what} rely on {}?", m(1)),
            "proved_in" => format!("Which {what} are proven secure in {}?", m(1)),
            "depends_on" => format!("Which {what} are built from {}?", m(1)),
            "pq_plausible" => format!("Which {what} are plausibly post-quantum?"),
            "quantum_vulnerable" => format!("Which {what} are broken by quantum algorithms?"),
            "tagged" => format!("Which {what} are {}-based?", m(1).replace('_', "-")),
            "setup" if matches!(more.args().get(1), Some(Term::Var(_))) => format!("What setup do {what} need?"),
            "setup" => format!("Which {what} have a {} setup?", m(1).replace('_', "-")),
            _ => format!("Which {what}, such that {}?", more.pretty()),
        };
    }
    let among = goals.get(1).and_then(|g| match g.args() {
        [Term::Var(_), k] if g.functor().is_some_and(|(n, _)| n == "kind") => Some(format!("Which {}s", kb.display(k))),
        _ => None,
    });
    if let (Some(which), [Term::Var(_), ..]) = (&among, args) {
        let said = match name {
            "pq_plausible" => "are plausibly post-quantum",
            "broken_by_quantum" | "quantum_vulnerable" => "are broken by quantum algorithms",
            "falsifiable" => "are falsifiable",
            "non_falsifiable" => "are not falsifiable",
            _ => "",
        };
        if !said.is_empty() {
            return format!("{which} {said}?");
        }
        if name == "setup" {
            return match &args[1] {
                Term::Var(_) => format!("{which} have which setup?"),
                kind => format!("{which} have a {} setup?", kb.display(kind).replace('_', "-")),
            };
        }
    }
    let asked = match (name, open(0), open(1)) {
        ("implies" | "implies_bb", true, false) => {
            let how = if name == "implies_bb" { " by a black-box construction" } else { "" };
            match among {
                Some(which) => format!("{which} yield {}{how}?", n(1)),
                None => format!("What yields {}{how}?", n(1)),
            }
        }
        ("implies" | "implies_bb", false, true) => match (among, name) {
            (Some(which), _) => format!("{which} follow from {}?", n(0)),
            (None, "implies_bb") => format!("What {} {} yield by a black-box construction?", does(0), n(0)),
            _ => format!("What {} {} yield?", does(0), n(0)),
        },
        ("implies", ..) => format!("{} {} yield {}?", does(0), n(0), n(1)),
        ("implies_bb", ..) => format!("Is there a black-box construction of {} from {}?", n(1), n(0)),
        ("bb_separated", false, true) => {
            format!("What {} {} provably not yield by a black-box construction?", does(0), n(0))
        }
        ("bb_separated", true, false) => {
            format!("What provably does not yield {} by a black-box construction?", n(1))
        }
        ("bb_separated", ..) => format!("Is there provably no black-box construction of {} from {}?", n(1), n(0)),
        ("equivalent" | "notion_equivalent", false, true) => match among {
            Some(which) => format!("{which} are equivalent to {}?", n(0)),
            None => format!("What is equivalent to {}?", n(0)),
        },
        ("equivalent" | "notion_equivalent", ..) => format!("Are {} and {} equivalent?", n(0), n(1)),
        ("equal", false, true) => format!("Which classes are equal to {}?", n(0)),
        ("equal", ..) => format!("Is {} equal to {}?", n(0), n(1)),
        ("subset", true, false) => format!("Which classes lie in {}?", n(1)),
        ("subset", false, true) => format!("Which classes contain {}?", n(0)),
        ("subset", ..) => format!("Is {} contained in {}?", n(0), n(1)),
        ("not_subset", true, false) => format!("Which classes do not lie in {}?", n(1)),
        ("not_subset", false, true) => format!("Which classes do not contain {}?", n(0)),
        ("not_subset", ..) => format!("Is {} not contained in {}?", n(0), n(1)),
        ("member", true, false) => format!("Which problems lie in {}?", n(1)),
        ("member", false, true) => format!("Which classes contain {}?", n(0)),
        ("member", ..) => format!("Is {} in {}?", n(0), n(1)),
        ("complete", true, false) => format!("Which problems are {}-complete?", n(1)),
        ("complete", false, true) => format!("For which classes is {} complete?", n(0)),
        ("complete", ..) => format!("Is {} {}-complete?", n(0), n(1)),
        ("notion_implies", true, false) => format!("What implies {}?", n(1)),
        ("notion_implies", false, true) => format!("What does {} imply?", n(0)),
        ("notion_implies", ..) => format!("Does {} imply {}?", n(0), n(1)),
        ("notion_separated", true, false) => format!("What provably does not imply {}?", n(1)),
        ("notion_separated", false, true) => format!("What does {} provably not imply?", n(0)),
        ("notion_separated", ..) => format!("Does {} provably not imply {}?", n(0), n(1)),
        ("complement", true, _) => "Which classes are closed under complement?".into(),
        ("complement", ..) => format!("Is {} closed under complement?", n(0)),
        ("concerns", true, false) => format!("Which open questions concern {}?", n(1)),
        ("closed_under_reductions", ..) => format!("Is {} closed under reductions?", n(0)),
        ("achieves", true, false) => format!("Which constructions of {} are there?", n(1)),
        ("achieves", false, true) => format!("What {} {} achieve?", does(0), n(0)),
        ("achieves", ..) => format!("{} {} achieve {}?", does(0), n(0), n(1)),
        ("relies_on", true, false) => format!("What relies on {}?", n(1)),
        ("relies_on", false, true) => format!("Which assumptions {} {} rely on?", does(0), n(0)),
        ("relies_on", ..) => format!("{} {} rely on {}?", does(0), n(0), n(1)),
        ("depends_on", true, false) => format!("What is built from {}?", n(1)),
        ("depends_on", false, true) => format!("What {} {} built from?", is(0), n(0)),
        ("depends_on", ..) => format!("{} {} built from {}?", is(0), n(0), n(1)),
        ("proved_in", true, false) => format!("What is proven secure in {}?", n(1)),
        ("proved_in", _, true) => format!("In which models {} {} proven secure?", is(0), n(0)),
        ("proved_in", ..) => format!("{} {} proven secure in {}?", is(0), n(0), n(1)),
        ("formalized", true, _) => format!("What is formalised in {}?", n(1)),
        ("formalized", _, true) => format!("Where {} {} formalised?", is(0), n(0)),
        ("formalized", ..) => format!("{} {} formalised in {}?", is(0), n(0), n(1)),
        ("setup", _, true) => format!("What setup {} {} need?", does(0), n(0)),
        ("setup", ..) => format!("{} {} have a {} setup?", does(0), n(0), n(1).replace('_', "-")),
        ("pq_alternative", true, false) => format!("What can {} stand in for against quantum computers?", n(1)),
        ("pq_alternative", ..) => format!("What can stand in for {} against quantum computers?", n(0)),
        ("pq_plausible", ..) => format!("{} {} plausibly post-quantum?", is(0), n(0)),
        ("quantum_vulnerable" | "broken_by_quantum", ..) => {
            format!("{} {} broken by quantum algorithms?", is(0), n(0))
        }
        ("falsifiable", ..) => format!("{} {} falsifiable?", is(0), n(0)),
        ("barrier", ..) => format!("Which barriers stand in the way of settling “{}”?", n(1)),
        ("holds", false, _) => asks_whether_it_stands(kb, &args[0], true),
        ("fails", false, _) => asks_whether_it_stands(kb, &args[0], false),
        _ => format!("Is it so that {}?", clause(kb, goal)),
    };
    sentence(&asked)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kb() -> KnowledgeBase {
        KnowledgeBase::load().unwrap()
    }

    /// Question, query, hypotheses.
    fn check(kb: &KnowledgeBase, table: &[(&str, &str, &str)]) {
        let wrong: Vec<String> = table
            .iter()
            .filter_map(|(question, query, hyps)| {
                let i = interpret(kb, question);
                let got = (i.query.clone().unwrap_or_default(), i.hypotheses.join("; "));
                (got != (query.to_string(), hyps.to_string()))
                    .then(|| format!("{question}\n    expected {query} | {hyps}\n    read     {} | {}", got.0, got.1))
            })
            .collect();
        assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
    }

    #[test]
    fn primitives_and_assumptions() {
        check(
            &kb(),
            &[
                ("Does OWF imply PKE?", "implies(owf, pke)", ""),
                ("Can we build public-key encryption from one-way functions?", "implies(owf, pke)", ""),
                ("Can PKE be based on LWE?", "implies(lwe, pke)", ""),
                ("Can one-way functions be turned into signatures?", "implies(owf, signature)", ""),
                ("Are one-way functions enough for signatures?", "implies(owf, signature)", ""),
                ("Do signatures require one-way functions?", "implies(signature, owf)", ""),
                ("Do we need one-way functions for signatures?", "implies(signature, owf)", ""),
                ("Is it known whether OWF implies PKE?", "implies(owf, pke)", ""),
                ("Are PRGs equivalent to OWFs?", "equivalent(prg, owf)", ""),
                ("Are PRGs and OWFs equivalent?", "equivalent(prg, owf)", ""),
                (
                    "Can we build key agreement from one-way functions in a black-box way?",
                    "implies_bb(owf, key_agreement)",
                    "",
                ),
                ("Is there a black-box separation between OWFs and PKE?", "bb_separated(owf, pke)", ""),
                (
                    "What is known about collision-resistant hash functions from one-way permutations?",
                    "implies(owp, crhf)",
                    "",
                ),
                ("What does a PRG give?", "implies(prg, Y)", ""),
                ("What follows from LWE?", "implies(lwe, Y)", ""),
                ("How do we construct collision-resistant hash functions?", "implies(Y, crhf)", ""),
                ("Which assumptions imply PKE?", "implies(Y, pke), kind(Y, assumption)", ""),
                ("What implies oblivious transfer?", "implies(Y, ot)", ""),
                ("Does collision resistance imply indistinguishability obfuscation?", "implies(crhf, io)", ""),
                ("Does OWF give IND-CCA2 secure public-key encryption?", "implies(owf, pke_cca)", ""),
            ],
        );
    }

    #[test]
    fn several_sources() {
        check(
            &kb(),
            &[
                ("Does iO plus one-way functions give public-key encryption?", "holds(pke)", "holds(io); holds(owf)"),
                ("Can we build PKE from iO and one-way functions?", "holds(pke)", "holds(io); holds(owf)"),
            ],
        );
    }

    #[test]
    fn hypotheses_and_existence() {
        check(
            &kb(),
            &[
                ("Assuming LWE, does leveled FHE exist?", "holds(leveled_fhe)", "holds(lwe)"),
                ("Assuming LWE, can we build PKE?", "holds(pke)", "holds(lwe)"),
                // What is assumed may be given apart from the question.
                ("Do one-way functions exist?", "holds(owf)", ""),
                ("Is LWE hard?", "holds(lwe)", ""),
                ("Is SIDH broken?", "fails(sidh)", ""),
                ("If P = NP, do one-way functions exist?", "holds(owf)", "subset(np, p)"),
                ("Does key agreement exist in Minicrypt?", "holds(key_agreement)", "holds(owf); fails(key_agreement)"),
                ("Do one-way functions imply P ≠ NP?", "not_subset(np, p)", "holds(owf)"),
                ("Does P = NP rule out one-way functions?", "fails(owf)", "subset(np, p)"),
                ("Does P = NP imply that one-way functions do not exist?", "fails(owf)", "subset(np, p)"),
            ],
        );
        let i = interpret(&kb(), "Suppose one-way functions exist but key agreement does not, which world are we in?");
        assert_eq!(i.hypotheses, ["holds(owf)", "fails(key_agreement)"]);
        assert_eq!(i.intent, Intent::Worlds);
    }

    #[test]
    fn classes() {
        check(
            &kb(),
            &[
                ("Is BPP in PH?", "subset(bpp, ph)", ""),
                ("Is NP contained in BQP?", "subset(np, bqp)", ""),
                ("Does PSPACE contain BQP?", "subset(bqp, pspace)", ""),
                ("Is P = NP?", "equal(p, np)", ""),
                ("Is IP equal to PSPACE?", "equal(ip, pspace)", ""),
                ("Is P ≠ NP?", "not_subset(np, p)", ""),
                ("If NP ⊆ BPP, does the polynomial hierarchy collapse?", "subset(ph, sigma2)", "subset(np, bpp)"),
                ("Does NP ⊆ P/poly imply that PH collapses?", "subset(ph, sigma2)", "subset(np, ppoly)"),
                ("Which classes contain BPP?", "subset(bpp, X)", ""),
            ],
        );
        let kb = kb();
        let i = interpret(&kb, "If P = NP, which worlds remain?");
        assert_eq!((i.intent, i.hypotheses), (Intent::Worlds, vec!["subset(np, p)".to_string()]));
        for q in ["What if P = NP?", "What does P = NP imply?", "What follows from P = NP?", "What happens if P = NP?"]
        {
            let i = interpret(&kb, q);
            assert_eq!((i.intent, i.hypotheses), (Intent::WhatIf, vec!["subset(np, p)".to_string()]), "{q}");
        }
    }

    #[test]
    fn constructions() {
        check(
            &kb(),
            &[
                ("Does Groth16 give a zkSNARK?", "achieves(groth16, zk_snark)", ""),
                ("Is Groth16 a zkSNARK?", "achieves(groth16, zk_snark)", ""),
                ("Is ML-KEM IND-CCA2 secure?", "achieves(ml_kem, pke_cca)", ""),
                ("What is Groth16 based on?", "relies_on(groth16, A)", ""),
                ("What does Schnorr rely on?", "relies_on(schnorr, A)", ""),
                ("Which assumptions does PLONK need?", "relies_on(plonk, A)", ""),
                ("Does PLONK use KZG?", "depends_on(plonk, kzg)", ""),
                ("Is Groth16 secure under q-DLOG?", "relies_on(groth16, q_dlog)", ""),
                ("Is Fiat-Shamir secure in the random oracle model?", "proved_in(fiat_shamir, rom)", ""),
                ("In which model is Groth16 proven secure?", "proved_in(groth16, M)", ""),
                ("Is Nova secure?", "proved_in(nova, M)", ""),
                ("What uses KZG?", "depends_on(C, kzg)", ""),
                ("Which schemes rely on the discrete logarithm?", "relies_on(C, dl)", ""),
                ("Which constructions achieve polynomial commitments?", "achieves(C, pcs)", ""),
                ("Which SNARKs rely on discrete logarithms?", "achieves(C, snark), relies_on(C, dl)", ""),
                ("Which SNARKs are transparent?", "achieves(C, snark), setup(C, transparent)", ""),
                ("Which polynomial commitments are post-quantum?", "achieves(C, pcs), pq_plausible(C)", ""),
                ("Which signatures are based on lattices?", "achieves(C, signature), tagged(C, lattice)", ""),
                ("Which SNARKs are pairing-based?", "achieves(C, snark), tagged(C, pairing)", ""),
                ("What are examples of folding schemes?", "achieves(C, folding_scheme)", ""),
                ("What are the known constructions of PKE?", "achieves(C, pke)", ""),
                ("Does Groth16 need a trusted setup?", "setup(groth16, S)", ""),
                ("Is Groth16 transparent?", "setup(groth16, transparent)", ""),
                ("Is ML-KEM machine-checked?", "formalized(ml_kem, T)", ""),
            ],
        );
    }

    /// What a cryptographer asks in passing.
    #[test]
    fn asked_in_passing() {
        check(
            &kb(),
            &[
                // Said of the rest, or of a scheme by the first word of its name.
                ("Is there a tight reduction from CDH to DDH?", "implies(cdh, ddh)", ""),
                ("Is Schnorr secure in the standard model?", "proved_in(schnorr, standard_model)", ""),
                ("Is Schnorr post-quantum secure?", "pq_plausible(schnorr)", ""),
                ("Is Signal formally verified?", "formalized(signal_protocol, T)", ""),
                ("Does Naor's commitment need pseudorandom generators?", "implies(commitment, prg)", ""),
                // Whether a primitive is safe, or needs a setup, depends on the construction.
                ("Is there a post-quantum SNARK?", "achieves(C, snark), pq_plausible(C)", ""),
                ("Do quantum computers break public-key encryption?", "achieves(C, pke), quantum_vulnerable(C)", ""),
                ("Does a SNARK need a trusted setup?", "achieves(C, snark), setup(C, S)", ""),
                ("Which SNARKs need no trusted setup?", "achieves(C, snark), setup(C, transparent)", ""),
                ("Are there SNARKs without random oracles?", "achieves(C, snark), proved_in(C, standard_model)", ""),
                ("Do SNARKs exist in the random oracle model?", "implies(random_oracle, snark)", ""),
                ("Does Groth16 rely on random oracles?", "proved_in(groth16, rom)", ""),
                // A scheme with no model on record: what it relies on.
                ("Is Kyber secure?", "relies_on(ml_kem, A)", ""),
                ("Which primitives are equivalent to one-way functions?", "equivalent(owf, Y), kind(Y, primitive)", ""),
                ("What is the weakest assumption for signatures?", "implies(Y, signature), kind(Y, assumption)", ""),
                ("What do we need for public-key encryption?", "implies(Y, pke)", ""),
                // Whoever solves the harder problem solves the other.
                ("Is LWE harder than SIS?", "implies(sis, lwe)", ""),
                ("Is CDH easier than DDH?", "implies(cdh, ddh)", ""),
                ("Does DDH reduce to CDH?", "implies(ddh, cdh)", ""),
                ("Is NL closed under complement?", "complement(nl, nl)", ""),
                ("Is NP closed under complement?", "equal(np, conp)", ""),
                ("Is graph isomorphism NP-complete?", "complete(graph_isomorphism, np)", ""),
                ("Is SAT in P?", "member(sat, p)", ""),
                ("Which classes are closed under complement?", "complement(X, X)", ""),
                ("Which assumptions are broken by quantum computers?", "broken_by_quantum(X), kind(X, assumption)", ""),
                ("Which assumptions are not falsifiable?", "non_falsifiable(X), kind(X, assumption)", ""),
                ("What are the open questions about FRI?", "concerns(Q, fri)", ""),
                ("Can SNARGs be based on falsifiable assumptions?", "kind(snark_from_falsifiable, K)", ""),
            ],
        );
        let kb = kb();
        // What cannot be read is not turned into something else.
        for q in [
            "Is Plonk better than Groth16?",
            "Is DDH hard in the generic group model?",
            "Can a commitment scheme be both statistically hiding and statistically binding?",
            "What is known about time-lock puzzles?",
            "What if the sky falls?",
        ] {
            let i = interpret(&kb, q);
            assert_eq!((i.intent, i.query), (Intent::Unknown, None), "{q}");
        }
        let read = |q: &str| interpret(&kb, q).reading;
        for (question, said) in [
            (
                "Is there a tight reduction from CDH to DDH?",
                "Does computational Diffie-Hellman yield decisional Diffie-Hellman? \
                 Not taken into account: tight security reduction.",
            ),
            (
                "Which primitives are equivalent to one-way functions?",
                "Which primitives are equivalent to one-way functions?",
            ),
            ("Which assumptions are post-quantum?", "Which assumptions are plausibly post-quantum?"),
            ("Is there a post-quantum SNARK?", "Which SNARKs are plausibly post-quantum?"),
            ("Is graph isomorphism NP-complete?", "Is graph isomorphism NP-complete?"),
            ("Does Groth16 rely on random oracles?", "Is Groth16 proven secure in the random oracle model?"),
            ("Is Groth16 post-quantum?", "Is Groth16 plausibly post-quantum?"),
        ] {
            assert_eq!(read(question), said);
        }
    }

    #[test]
    fn quantum_attacks_and_the_rest() {
        check(
            &kb(),
            &[
                // The positive statement: a broken scheme is answered with no.
                ("Is Groth16 post-quantum?", "pq_plausible(groth16)", ""),
                ("Is LWE secure against quantum computers?", "pq_plausible(lwe)", ""),
                ("Is factoring broken by quantum computers?", "broken_by_quantum(factoring)", ""),
                ("Do quantum computers break Groth16?", "quantum_vulnerable(groth16)", ""),
                ("What is a post-quantum alternative to KZG?", "pq_alternative(kzg, Y)", ""),
                ("Does IND-CPA imply IND-CCA2?", "notion_implies(ind_cpa, ind_cca2)", ""),
                ("What does IND-CCA2 imply?", "notion_implies(ind_cca2, N)", ""),
                ("Is DDH falsifiable?", "falsifiable(ddh)", ""),
                ("What are the barriers to proving P ≠ NP?", "barrier(B, p_vs_np)", ""),
                ("implies_bb(owf, X)", "implies_bb(owf, X)", ""),
            ],
        );
        let kb = kb();
        assert_eq!(interpret(&kb, "What is iO?").intent, Intent::Explain { of: "io".into() });
        assert_eq!(interpret(&kb, "What is Pessiland?").intent, Intent::Explain { of: "pessiland".into() });
        assert_eq!(interpret(&kb, "What is the weather like?").intent, Intent::Unknown);
        assert_eq!(interpret(&kb, "Does Groth16 give coffee?").intent, Intent::Unknown);
        assert_eq!(interpret(&kb, "Is Groth16 expensive to buy?").intent, Intent::Unknown);
        assert_eq!(interpret(&kb, "What is post-quantum security?").concepts, ["post_quantum_security"]);
    }

    #[test]
    fn the_reading_says_what_is_asked() {
        let kb = kb();
        let read = |q: &str| interpret(&kb, q).reading;
        for (question, said) in [
            ("Is Groth16 post-quantum?", "Is Groth16 plausibly post-quantum?"),
            ("Are BLS signatures post-quantum?", "Are BLS signatures plausibly post-quantum?"),
            ("Do one-way functions exist?", "Do one-way functions exist?"),
            ("Is LWE hard?", "Is learning with errors hard?"),
            ("Is ETH true?", "Does the exponential time hypothesis hold?"),
            ("If P = NP, do NIZKs exist?", "Do NIZKs for NP exist? Assuming: NP ⊆ P."),
            ("OWF => PKE", "Do one-way functions yield public-key encryption (IND-CPA)?"),
            (
                "PKE from OWFs in a black-box way",
                "Is there a black-box construction of public-key encryption (IND-CPA) from one-way functions?",
            ),
            ("Is Groth16 secure in the ROM?", "Is Groth16 proven secure in the random oracle model?"),
            ("Which SNARKs rely on discrete logarithms?", "Which SNARKs rely on discrete logarithm?"),
            ("Which assumptions imply PKE?", "Which assumptions yield public-key encryption (IND-CPA)?"),
            ("What is iO?", "What is indistinguishability obfuscation?"),
            ("What is a PRG?", "What are pseudorandom generators?"),
        ] {
            assert_eq!(read(question), said);
        }
        assert_eq!(read("Is P = NP?"), "Is P equal to NP?");
    }

    #[test]
    fn what_is_not_so() {
        check(
            &kb(),
            &[
                ("What cannot be built from one-way functions in a black-box way?", "bb_separated(owf, Y)", ""),
                ("What does not follow from OWFs by a black-box construction?", "bb_separated(owf, Y)", ""),
                ("What is separated from one-way functions?", "bb_separated(owf, Y)", ""),
                (
                    "Which primitives have no black-box construction from one-way functions?",
                    "bb_separated(owf, Y), kind(Y, primitive)",
                    "",
                ),
                (
                    "From what is there no black-box construction of key agreement?",
                    "bb_separated(Y, key_agreement)",
                    "",
                ),
                ("Is there no black-box construction of PKE from OWFs?", "bb_separated(owf, pke)", ""),
                (
                    "Why is there no black-box construction of key agreement from one-way permutations?",
                    "bb_separated(owp, key_agreement)",
                    "",
                ),
                ("Is it known whether or not OWF implies PKE?", "implies(owf, pke)", ""),
                ("Can't we build key agreement from one-way functions?", "implies(owf, key_agreement)", ""),
                ("Do one-way functions not exist?", "fails(owf)", ""),
                ("If P = NP, do one-way functions not exist?", "fails(owf)", "subset(np, p)"),
                ("Which classes do not contain NP?", "not_subset(np, X)", ""),
                ("Which classes are not contained in P?", "not_subset(X, p)", ""),
                ("What does IND-CPA not imply?", "notion_separated(ind_cpa, N)", ""),
                ("Which SNARKs are not post-quantum?", "achieves(C, snark), quantum_vulnerable(C)", ""),
                ("Is Groth16 not post-quantum?", "quantum_vulnerable(groth16)", ""),
                ("Which assumptions are not broken by quantum computers?", "pq_plausible(X), kind(X, assumption)", ""),
                ("Which SNARKs do not need a trusted setup?", "achieves(C, snark), setup(C, transparent)", ""),
                // What is not on record is no answer.
                ("Which SNARKs do not rely on the discrete logarithm?", "", ""),
                ("What is not equivalent to one-way functions?", "", ""),
            ],
        );
    }

    #[test]
    fn lists_from_the_other_side() {
        check(
            &kb(),
            &[
                ("What relies on LWE?", "relies_on(C, lwe)", ""),
                ("What can be based on LWE?", "implies(lwe, Y)", ""),
                ("Which schemes are proven secure in the random oracle model?", "proved_in(C, rom)", ""),
                ("What has a proof in the ROM?", "proved_in(C, rom)", ""),
                ("Which classes contain SAT?", "member(sat, X)", ""),
                ("Which problems are complete for NP?", "complete(X, np)", ""),
                ("What can LWE replace against quantum computers?", "pq_alternative(Y, lwe)", ""),
                ("What can replace KZG against quantum computers?", "pq_alternative(kzg, Y)", ""),
                ("Is the forking lemma formalised in EasyCrypt?", "formalized(forking_lemma, easycrypt)", ""),
            ],
        );
    }

    /// The same goals but for the names of variables.
    fn same_goals(query: Option<&str>, goals: &[Term]) -> bool {
        let shape = |goals: &[Term]| {
            let mut names: Vec<String> = Vec::new();
            let mut one = |t: &Term| match t {
                Term::Var(v) => {
                    let v = v.to_string();
                    let i = names.iter().position(|n| *n == v).unwrap_or_else(|| {
                        names.push(v);
                        names.len() - 1
                    });
                    format!("?{i}")
                }
                t => t.pretty(),
            };
            let goal = |g: &Term| (g.functor().map(|f| f.0.to_string()), g.args().iter().map(&mut one).collect());
            goals.iter().map(goal).collect::<Vec<(Option<String>, Vec<String>)>>()
        };
        query.and_then(|q| kurt_logic::parse_query(q).ok()).is_some_and(|q| shape(&q) == shape(goals))
    }

    /// What Kurt says a query asks, it reads as that query: the words under
    /// an answer can be typed in, changed, and asked again.
    #[test]
    fn its_own_words_are_read_back() {
        let kb = kb();
        let mut wrong = Vec::new();
        for query in [
            "implies(owf, X)",
            "implies(lwe, X)",
            "implies(X, pke)",
            "implies(X, key_agreement)",
            "implies(owf, pke)",
            "implies(X, pke), kind(X, assumption)",
            "implies(owf, X), kind(X, primitive)",
            "implies_bb(owf, X)",
            "implies_bb(X, key_agreement)",
            "implies_bb(owf, pke)",
            "bb_separated(owf, X)",
            "bb_separated(io, X)",
            "bb_separated(X, key_agreement)",
            "bb_separated(owf, pke)",
            "equivalent(owf, X)",
            "equivalent(owf, prg)",
            "equal(np, X)",
            "equal(p, np)",
            "subset(X, np)",
            "subset(np, X)",
            "subset(p, np)",
            "not_subset(np, X)",
            "not_subset(X, np)",
            "not_subset(np, p)",
            "member(sat, X)",
            "member(X, np)",
            "member(sat, np)",
            "complete(X, np)",
            "complete(sat, X)",
            "complete(sat, np)",
            "notion_implies(ind_cca2, X)",
            "notion_implies(X, ind_cca2)",
            "notion_implies(ind_cca2, ind_cpa)",
            "notion_separated(ind_cpa, X)",
            "notion_separated(X, ind_cca2)",
            "notion_separated(ind_cpa, ind_cca2)",
            "notion_equivalent(ind_cca2, X)",
            "complement(X, X)",
            "complement(szk, szk)",
            "closed_under_reductions(np)",
            "concerns(X, fri)",
            "achieves(X, snark)",
            "achieves(X, folding_scheme)",
            "achieves(groth16, X)",
            "achieves(groth16, snark)",
            "relies_on(X, dl)",
            "relies_on(X, lwe)",
            "relies_on(schnorr, X)",
            "relies_on(schnorr, dl)",
            "depends_on(X, kzg)",
            "depends_on(X, fiat_shamir)",
            "depends_on(plonk, X)",
            "depends_on(plonk, kzg)",
            "proved_in(schnorr, X)",
            "proved_in(X, rom)",
            "proved_in(X, agm)",
            "proved_in(schnorr, rom)",
            "formalized(X, easycrypt)",
            "formalized(game_hopping, X)",
            "formalized(game_hopping, easycrypt)",
            "setup(groth16, X)",
            "setup(stark, transparent)",
            "setup(X, transparent), kind(X, construction)",
            "pq_alternative(kzg, X)",
            "pq_alternative(X, lwe)",
            "pq_plausible(stark)",
            "quantum_vulnerable(groth16)",
            "broken_by_quantum(dl)",
            "falsifiable(lwe)",
            "barrier(X, p_vs_np)",
            "holds(owf)",
            "holds(lwe)",
            "fails(owf)",
            "achieves(X, snark), relies_on(X, dl)",
            "achieves(X, snark), proved_in(X, rom)",
            "achieves(X, snark), depends_on(X, kzg)",
            "achieves(X, snark), pq_plausible(X)",
            "achieves(X, snark), quantum_vulnerable(X)",
            "achieves(X, snark), setup(X, transparent)",
            "achieves(X, snark), setup(X, S)",
            "achieves(X, snark), tagged(X, hash)",
            "pq_plausible(X), kind(X, assumption)",
            "broken_by_quantum(X), kind(X, assumption)",
            "non_falsifiable(X), kind(X, assumption)",
        ] {
            let goals = kurt_logic::parse_query(query).unwrap();
            let words = question_of(&kb, &goals);
            let read = interpret(&kb, &words);
            if !same_goals(read.query.as_deref(), &goals) || !read.hypotheses.is_empty() {
                wrong.push(format!("{query}\n    said \"{words}\"\n    read {:?} {:?}", read.query, read.hypotheses));
            }
        }
        assert!(wrong.is_empty(), "\n{} are not:\n{}", wrong.len(), wrong.join("\n"));
    }

    #[test]
    fn reads_what_someone_assumes() {
        let kb = kb();
        let read =
            |text: &str| read_assumptions(&kb, text).map(|v| v.iter().map(Term::pretty).collect::<Vec<_>>().join("; "));
        assert_eq!(read("P = NP").as_deref(), Ok("subset(np, p)"));
        assert_eq!(read("P ≠ NP").as_deref(), Ok("not_subset(np, p)"));
        assert_eq!(read("iO and one-way functions exist").as_deref(), Ok("holds(io); holds(owf)"));
        assert_eq!(read("LWE is easy, holds(ddh)").as_deref(), Ok("fails(lwe); holds(ddh)"));
        assert_eq!(read("subset(np, bpp); OWF; one-way functions").as_deref(), Ok("subset(np, bpp); holds(owf)"));
        assert_eq!(read("").as_deref(), Ok(""));
        assert_eq!(read("P = NP, the moon is cheese"), Err("the moon is cheese".into()));
        assert_eq!(read("holds(X)"), Err("holds(X)".into()), "an assumption has no variables");
    }
}
