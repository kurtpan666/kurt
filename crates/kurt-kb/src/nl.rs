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

use crate::maps::{asks_whether_it_stands, both_primitives, clause, homomorphic, is_one_of, noun, one_of, sentence};
use crate::verdict::denial;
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
    let main = asked_plainly(&main);
    let mut hypotheses: Vec<String> = Vec::new();
    let suppose = |hypotheses: &mut Vec<String>, more: Vec<String>| {
        for h in more {
            if !hypotheses.contains(&h) {
                hypotheses.push(h);
            }
        }
    };
    for clause in &clauses {
        suppose(&mut hypotheses, parse_statements(kb, clause));
    }
    let mut asked = Asked::new(kb, &main);
    suppose(&mut hypotheses, asked.take_world());
    asked.supposed = !clauses.is_empty() || asked.in_world;
    asked.falls |= falls(&hypotheses);
    asked.quantum = hypotheses == ["quantum_adversary"];

    let mut read = asked.read();
    suppose(&mut hypotheses, std::mem::take(&mut read.given));
    // What quantum computers break is known without supposing that there are any.
    if asked.quantum && read.goals.iter().any(|g| QUANTUM_GOALS.iter().any(|p| g.starts_with(p))) {
        hypotheses.clear();
    }
    if read.intent == Intent::WhatIf && hypotheses.is_empty() {
        // "What if KZG is broken?" asks what is built from it, and nothing is
        // known about "What if the sky falls?".
        read = clauses
            .iter()
            .find_map(|c| broken_scheme(kb, c))
            .map_or_else(Read::unknown, |scheme| Read::which(vec![format!("depends_on(C, {scheme})")]));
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
    /// The same without the names in it: what is said about them.
    said: String,
    spots: Vec<Spot>,
    /// Said of the rest, and no subject of its own: "tight", "post-quantum".
    how: Vec<Spot>,
    in_world: bool,
    /// Something is supposed, so that the question is what follows from it.
    supposed: bool,
    /// Something is supposed to fall, and with it what rests on it.
    falls: bool,
    /// All that is supposed is that there are quantum computers.
    quantum: bool,
}

/// Verbs that say that the left side has the right side for a consequence.
const IMPLIES: [&str; 20] = [
    "imply",
    "implies",
    "yield",
    "yields",
    "entail",
    "entails",
    "mean",
    "means",
    "mean that",
    "means that",
    "lead to",
    "leads to",
    "give",
    "gives",
    "make",
    "makes",
    "=>",
    "->",
    "⇒",
    "→",
];

/// Verbs that say that the right side falls with the left one.
const RULES_OUT: [&str; 14] = [
    "rule out",
    "rules out",
    "exclude",
    "excludes",
    "preclude",
    "precludes",
    "refute",
    "refutes",
    "contradict",
    "contradicts",
    "kill",
    "kills",
    "destroy",
    "destroys",
];

/// Of an algorithm or an attack: what it does to the right side.
const BREAKS: [&str; 6] = ["break", "breaks", "solve", "solves", "defeat", "defeats"];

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

/// What is asked of quantum computers.
const QUANTUM_GOALS: [&str; 3] = ["pq_plausible(", "quantum_vulnerable(", "broken_by_quantum("];

const SETUP: [&str; 4] = ["setup", "transparent", "trusted", "ceremony"];

/// What is on record of a scheme besides its security, as predicates.
const TRAITS: [&str; 4] = ["malleable(", "is_homomorphic(", "homomorphic(", "deterministic("];

/// What of the messages can be computed from their ciphertexts.
const HOMOMORPHIC: [(&[&str], &str); 3] = [
    (&["additively", "additive", "linearly", "linear"], "additive"),
    (&["multiplicatively", "multiplicative"], "multiplicative"),
    (&["fully"], "full"),
];

impl<'a> Asked<'a> {
    fn new(kb: &'a KnowledgeBase, text: &str) -> Asked<'a> {
        let lower = text.to_ascii_lowercase();
        let (spots, how) = named(kb, text, &lower);
        let said = without_names(&without_names(&lower, &spots), &how);
        let falls = says(&said, &["assumption that fails"]);
        let supposed = false;
        Asked { kb, text: text.to_string(), lower, said, spots, how, in_world: false, supposed, falls, quantum: false }
    }

    fn says(&self, phrases: &[&str]) -> bool {
        says(&self.lower, phrases)
    }

    /// Whether the question asks for what is safe from quantum computers, or
    /// for what is not. None if it does not speak of them.
    fn quantum_safe(&self) -> Option<bool> {
        if self.says(&QUANTUM) {
            Some(asks_for_safe(&self.lower))
        } else if self.quantum {
            let there = ["sound", "happens to", "happen to", "are there", "is there"];
            stands(&self.said).or_else(|| self.says(&there).then_some(true))
        } else {
            None
        }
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
        let named = |id: &str| asked.iter().any(|t| t.args().iter().any(|a| *a == Term::sym(id)));
        // CCA-secure encryption is a sort of encryption.
        let refines = |c: &crate::Concept, id: &str| c.refines.as_ref().is_some_and(|r| r.base == id || r.notion == id);
        let there = |id: &str| named(id) || self.kb.concepts().iter().any(|c| refines(c, id) && named(&c.id));
        let taken = |s: &Spot| match s.id.as_str() {
            "black_box_separation" => is(&["implies_bb", "bb_separated"]),
            "post_quantum_security" => {
                is(&["pq_plausible", "pq_alternative", "quantum_vulnerable", "broken_by_quantum"])
            }
            "falsifiability" => is(&["falsifiable"]),
            "crs_model" => is(&["setup"]) || there("crs_model"),
            "rom" | "random_oracle" => there("rom") || there("random_oracle"),
            "binding" => there("binding") || there("commitment") || there("pcs"),
            "commitment" => ["commitment", "commitment_sh", "commitment_sb"].into_iter().any(there),
            // Encryption is asked for by what it has to be.
            id if s.kind == Kind::Primitive && is(&["notion_implies", "notion_separated", "has_notion", "lacks"]) => {
                there(id) || self.notions_of(id).iter().any(|n| there(n))
            }
            "nm_cpa" => there("nm_cpa") || there("simulation_extractability") || is(&["malleable"]),
            // "Is factoring in P?" asks whether it is easy.
            id if EASY.contains(&id) => there(id) || is(&["holds", "fails"]),
            "bqp" => there("bqp") || is(&["pq_plausible", "broken_by_quantum"]),
            // What a construction achieves falls with its proof.
            _ if is(&["undermined", "pq_plausible", "quantum_vulnerable"]) => {
                let achieves = |c: &Spot| self.kb.holds(&atom("achieves", &[&c.id, &self.primitive(s)]));
                there(&s.id) || self.spots.iter().any(|c| c.is_scheme() && achieves(c))
            }
            id => there(id) || there(&self.primitive(s)) || self.is_own_name(s),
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

    fn read(&self) -> Read {
        if self.of_another_sort() {
            return Read::unknown();
        }
        let read = self.read_all();
        // "Which SNARKs have a linear-time prover?" is not answered by all
        // the SNARKs there are.
        let lists =
            |g: &String| g.starts_with("achieves(C, ") || g == "kind(X, construction)" || g == "kind(C, construction)";
        if read.intent == Intent::Which && read.goals.iter().any(lists) && !self.understood() {
            return Read::unknown();
        }
        // What nothing on record has may be had by what is not on record:
        // "Which signatures are homomorphic?".
        let by_property = |g: &String| {
            TRAITS.iter().any(|t| g.starts_with(t) && g[t.len()..].starts_with('C'))
                || g.starts_with("has_notion(C, ")
                || g.starts_with("lacks(C, ")
        };
        if read.intent == Intent::Which && read.goals.iter().any(by_property) && !self.has_answers(&read.goals) {
            return Read::unknown();
        }
        // Nor "Is it statistically sound?" by its being sound.
        const HOW_WELL: [&str; 8] = [
            "perfect",
            "perfectly",
            "statistical",
            "statistically",
            "unconditional",
            "unconditionally",
            "information-theoretic",
            "information-theoretically",
        ];
        let of_a_notion = |g: &String| g.starts_with("has_notion(") || g.starts_with("lacks(");
        let told = self.spots.iter().any(|s| ["commitment_sh", "commitment_sb"].contains(&s.id.as_str()));
        if read.goals.iter().any(of_a_notion) && self.says(&HOW_WELL) && !told {
            return Read::unknown();
        }
        read
    }

    /// "Does DDH give ring signatures?" is not answered by what it gives of
    /// the ordinary ones.
    fn of_another_sort(&self) -> bool {
        const SORTS: &str = "ring group blind threshold aggregate multi adaptor attribute-based functional proxy \
            designated-verifier undeniable linkable traceable redactable sanitizable structure-preserving forward-secure \
            deniable searchable order-preserving order-revealing witness broadcast updatable laconic registered trapdoor \
            equivocal extractable universal lossy oblivious constrained verifiable key-homomorphic distributed \
            time-lock timed certificateless multi-key non-interactive";
        let plain = ["signature", "pke", "ske", "commitment", "crhf", "prf", "prg", "mac"];
        self.spots.iter().filter(|s| plain.contains(&s.id.as_str())).any(|s| {
            let named = |o: &Spot| o.start < s.start && self.lower[o.end.min(s.start)..s.start].trim().is_empty();
            let sort = last_word(&self.lower[..s.start], &[]).is_some_and(|w| SORTS.split(' ').any(|k| k == w));
            sort && !self.spots.iter().any(named)
        })
    }

    /// Whether everything that is said of what a list is to hold is something
    /// that Kurt has on record.
    fn understood(&self) -> bool {
        const PLAIN: &str = "which what what's list all the a an of for in on to with and or nor but both either \
            neither also too as well then that these those this there there's their them they it its one ones is are \
            be been do does did can could possible have has had we you i us me give show name tell any some every \
            each other only just still yet today currently now exist exists existing known know kurt common standard \
            popular cryptographic if not no without cannot from under by against given assuming supposing provided \
            based using relying built build constructed made obtained need needs require requires rely relies rest \
            rests depend depends use uses assume assumes avoid follow scheme schemes construction constructions \
            primitive primitives system systems cryptosystem cryptosystems protocol protocols proof proofs argument \
            arguments example examples instance instances candidate candidates instantiations implementations \
            assumption assumptions model models proven proved provably achieve achieves satisfy satisfies provide \
            provides holds hold hard easy true enough";
        const CONDITIONS: &str = "secure security sound safe insecure broken break breaks fail fails fall falls \
            survive survives remain remains stay stays resist resists resistant resisting withstand vulnerable attacks \
            attack quantum post-quantum postquantum post quantum-safe quantum-secure quantum-resistant computer \
            computers adversaries adversary algorithms algorithm shor shor's plausibly transparent trusted setup \
            setups ceremony universal circuit-specific malleable homomorphic deterministic lattice-based lattice \
            pairing-based pairing hash-based hash code-based code";
        let kinds = HOMOMORPHIC.iter().flat_map(|(words, _)| *words).filter(|_| self.says(&["homomorphic"]));
        let known: Vec<&str> =
            PLAIN.split_whitespace().chain(CONDITIONS.split_whitespace()).chain(kinds.copied()).collect();
        self.said
            .split(|c: char| !c.is_alphanumeric() && c != '-' && c != '\'')
            .map(|w| w.trim_matches(['-', '\'']))
            .all(|w| w.is_empty() || w.ends_with("n't") || known.contains(&w))
    }

    fn read_all(&self) -> Read {
        if self.says(&["world", "worlds", "impagliazzo", "impagliazzo's"])
            || self.spots.iter().any(|s| s.kind == Kind::World) && (self.supposed || self.says(&["we"]))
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
        // "Can homomorphic encryption be CCA secure?"
        if !spots.iter().any(|s| s.is_scheme())
            && let Some((what, never)) = spots.windows(2).find_map(|w| never(self.kb, w[0], w[1]))
        {
            let is_primitive = self.kb.concept(&never).is_some_and(|c| c.kind == Kind::Primitive);
            let predicate = match (negated(&self.said), is_primitive) {
                (true, _) => "lacks",
                (false, true) => "achieves",
                (false, false) => "has_notion",
            };
            return Read::whether(format!("{predicate}({what}, {never})"));
        }
        if let Some(read) = self.about_scheme(&spots) {
            return read;
        }
        match spots.as_slice() {
            [] => match self.spots.first() {
                Some(q) => Read::explain(&q.id),
                None if self.supposed && !self.of_something_else() => {
                    Read { intent: Intent::WhatIf, goals: Vec::new(), given: Vec::new() }
                }
                None => Read::unknown(),
            },
            [x] => self.about_one(x),
            many => match (self.about_many(many), self.open_question()) {
                // "Can SNARGs be based on falsifiable assumptions?"
                (read, Some(q)) if read.intent == Intent::Unknown => Read::explain(&q),
                (read, _) => read,
            },
        }
    }

    /// "If DDH is easy, is Threema broken?" asks about something that Kurt
    /// does not know, and "Is cryptography possible?" about everything.
    fn of_something_else(&self) -> bool {
        const WHETHER: [&str; 12] =
            ["is", "are", "was", "does", "do", "did", "can", "could", "will", "would", "has", "have"];
        const ALL: [&str; 17] = [
            "cryptography",
            "cryptographic",
            "crypto",
            "anything",
            "something",
            "everything",
            "nothing",
            "it",
            "we",
            "i",
            "there",
            "any",
            "all",
            "this",
            "that",
            "consequences",
            "implications",
        ];
        says_first(&self.lower, &WHETHER) && !self.says(&ALL)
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
            ("proof systems", "construction"),
            ("cryptosystems", "construction"),
            ("protocols", "protocol"),
        ];
        // "What is provably secure under LWE?"
        let secure = self.says(&["what is secure", "what's secure", "proven secure", "provably secure"]);
        let anything = ("what", "construction");
        let named = kinds.iter().find(|(word, _)| self.says(&[word]));
        let (word, kind) = named.or((secure && self.spots.is_empty()).then_some(&anything))?;
        // "Which searchable encryption schemes …" are after those of a sort
        // that Kurt does not know.
        const PLAIN: [&str; 20] = [
            "which",
            "what",
            "list",
            "all",
            "of",
            "the",
            "these",
            "those",
            "known",
            "existing",
            "other",
            "are",
            "there",
            "cryptographic",
            "common",
            "standard",
            "popular",
            "practical",
            "and",
            "or",
        ];
        let before = find(&self.lower, &[word]).map_or("", |(at, _)| &self.lower[..at]);
        let asked = find(before, &["which", "what", "list"]).map_or(before, |(at, _)| &before[at..]);
        if last_word(asked, &PLAIN).is_some() {
            return Some(Read::unknown());
        }
        let goal = if let Some(safe) = self.quantum_safe() {
            match *kind {
                _ if safe => "pq_plausible(X)",
                "assumption" => "broken_by_quantum(X)",
                _ => "quantum_vulnerable(X)",
            }
        } else if let Some(standing) = self.standing("X").filter(|_| *kind != "assumption") {
            return Some(Read::which(vec![standing, format!("kind(X, {kind})")]));
        } else if self.says(&["falsifiable", "non-falsifiable"]) && *kind == "assumption" {
            if self.says(&["not", "non-falsifiable"]) { "non_falsifiable(X)" } else { "falsifiable(X)" }
        } else if let Some(said) = trait_of(&self.said, "X").filter(|_| *kind != "assumption") {
            if negated(&self.said) {
                return Some(Read::unknown());
            }
            return Some(Read::which(vec![said, format!("kind(X, {kind})")]));
        } else if self.says(&SETUP) && *kind == "construction" {
            return Some(Read::which(vec![
                format!("setup(X, {})", setup(&self.lower)),
                "kind(X, construction)".into(),
            ]));
        } else {
            return None;
        };
        Some(Read::which(vec![goal.into(), format!("kind(X, {kind})")]))
    }

    /// What is asked of constructions C of `x` besides, each in its part of
    /// the question: "are both transparent and post-quantum". None if they
    /// are not to be of some family, which is not on record.
    fn conditions(&self, x: &Spot) -> Option<Vec<String>> {
        const FAMILIES: [(&str, &str); 4] =
            [("lattice*", "lattice"), ("pairing*", "pairing"), ("hash-based", "hash"), ("code-based", "code")];
        // "What is a pairing?" names one, and asks for no family.
        let text = without_names(&self.lower, &self.spots);
        let parts: Vec<String> =
            text.split([',', ';']).flat_map(split_conjunction).filter(|p| !p.trim().is_empty()).collect();
        let part = |words: &[&str]| parts.iter().find(|p| says(p, words));
        let mut out = Vec::new();
        if let Some(p) = part(&SETUP) {
            out.push(format!("setup(C, {})", setup(p)));
        }
        let safe = part(&QUANTUM).map(|p| asks_for_safe(p));
        if let Some(safe) = safe.or_else(|| self.quantum_safe().filter(|_| self.quantum)) {
            out.push(if safe { "pq_plausible(C)" } else { "quantum_vulnerable(C)" }.into());
        }
        for (word, tag) in FAMILIES {
            if let Some(p) = part(&[word]) {
                if negated(p) || says(p, &["without"]) {
                    return None;
                }
                out.push(format!("tagged(C, {tag})"));
            }
        }
        for p in &parts {
            match trait_of(p, "C") {
                // "Which SNARKs are not malleable?"
                Some(t) if negated(p) && t.starts_with("malleable") => {
                    let proves =
                        self.kb.concept(&x.id).is_some_and(|c| c.tags.iter().any(|t| t == "snark" || t == "zk"));
                    let notion = if proves { "simulation_extractability" } else { "nm_cpa" };
                    out.push(format!("has_notion(C, {notion})"));
                }
                Some(_) if negated(p) => return None,
                Some(t) => out.push(t),
                None => {}
            }
        }
        Some(out)
    }

    /// The constructions of `x` of which the rest is said.
    fn constructions(&self, x: &Spot, mut said: Vec<String>) -> Read {
        // "Which encryption schemes are deterministic?" Textbook RSA is one,
        // but no secure one.
        let is_trait = |g: &String| TRAITS.iter().any(|t| g.starts_with(t));
        let secure = says(&self.lower[x.start..x.end], &["secure", "security", "cpa", "ind-cpa"]);
        if x.id == "pke"
            && !secure
            && let Some(i) = said.iter().position(is_trait)
        {
            let first = said.remove(i);
            said.splice(0..0, [first, "kind(C, construction)".into(), "tagged(C, encryption)".into()]);
        } else {
            said.insert(0, format!("achieves(C, {})", x.id));
        }
        Read::which(said)
    }

    /// "Which SNARKs break?", where something is supposed to fall, and
    /// "Which SNARKs are secure?", where something is supposed to hold.
    fn standing(&self, of: &str) -> Option<String> {
        if self.quantum {
            return None;
        }
        match stands(&self.said) {
            Some(false) if self.falls => Some(format!("undermined({of})")),
            Some(true) if self.supposed && !self.falls || self.says(&["assumption that holds"]) => {
                Some(format!("grounded({of})"))
            }
            _ => None,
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
    /// P ≠ NP?", "Does P = NP rule out one-way functions?", "Does breaking
    /// RSA give an algorithm for factoring?".
    fn statements(&self) -> Option<Read> {
        let classes = |text: &str| !class_relations(self.kb, text).is_empty();
        let collapse = |text: &str| says(&text.to_ascii_lowercase(), &["collapse", "collapses"]);
        let falls = |given: &[String]| given.iter().any(|h| h.starts_with("fails("));
        let what_if = |given| Read { intent: Intent::WhatIf, goals: Vec::new(), given };
        if let Some((at, end)) = find(&self.said, &IMPLIES) {
            let (left, right) = (self.subject(at), &self.text[end..]);
            let given = parse_statements(self.kb, &left);
            let supposes = classes(&left) || falls(&given);
            if !given.is_empty() && (supposes || classes(right) || collapse(right) || self.denies(right)) {
                return Some(match self.outcome(right, &given) {
                    Some(read) => read.given(given),
                    None => what_if(given),
                });
            }
            // "What would it mean for LWE to be easy?"
            let given = parse_statements(self.kb, right);
            if says_last(&left.to_ascii_lowercase(), &["it"]) && !given.is_empty() {
                return Some(what_if(given));
            }
        }
        if let Some((at, end)) = find(&self.said, &[&RULES_OUT[..], &BREAKS].concat()) {
            let (left, right) = (self.subject(at), &self.text[end..]);
            let given = parse_statements(self.kb, &left);
            let supposes = classes(&left) || falls(&given);
            // "Do quantum computers break LWE?" is a question about LWE.
            let rules_out = says(&self.said[at..end], &RULES_OUT) && given.iter().any(|h| h != "quantum_adversary");
            if supposes || rules_out {
                if let Some(goal) = self.goal(right, true) {
                    let other = match (goal.strip_prefix("holds("), goal.strip_prefix("fails(")) {
                        (Some(x), _) => format!("fails({x}"),
                        (_, Some(x)) => format!("holds({x}"),
                        _ => goal,
                    };
                    return Some(Read::whether(other).given(given));
                }
                if let Some(read) = self.outcome(right, &given) {
                    return Some(read.given(given));
                }
                if supposes {
                    return Some(what_if(given));
                }
            }
        }
        const FROM: [&str; 8] = [
            "follows from",
            "follow from",
            "consequence of",
            "consequences of",
            "implication of",
            "implications of",
            "happens with",
            "changes with",
        ];
        if let Some((at, end)) = find(&self.said, &FROM) {
            let given = parse_statements(self.kb, &self.text[end..]);
            if falls(&given) {
                return Some(match self.goal(&self.text[..at], true) {
                    Some(goal) => Read::whether(goal).given(given),
                    None => what_if(given),
                });
            }
        }
        if classes(&self.text) {
            let from = self.says(&["follows from", "follow from", "consequence", "consequences", "happens", "changes"]);
            if from || self.says(&["what does", "what would", "what do"]) {
                return Some(what_if(parse_statements(self.kb, &self.text)));
            }
            return self.goal(&self.text, true).map(Read::whether);
        }
        (collapse(&self.text) && self.spots.iter().any(|s| s.id == "ph"))
            .then(|| self.goal(&self.text, true).map(Read::whether))
            .flatten()
    }

    /// What the question says before a verb at `at`, without a denial of that
    /// verb: "Which primitives don't one-way functions", "Does P = NP not".
    fn subject(&self, at: usize) -> String {
        let text = self.text[..at].trim_end();
        let text = text.strip_suffix(" not").unwrap_or(text);
        let first = self.spots.first().map_or(0, |s| s.start.min(text.len()));
        let denies = |w: &&str| ["not", "cannot"].contains(w) || w.ends_with("n't");
        let head: Vec<&str> = text[..first].split_whitespace().filter(|w| !denies(w)).collect();
        format!("{} {}", head.join(" "), &text[first..])
    }

    /// Whether a piece of the question says that what it names falls.
    fn denies(&self, text: &str) -> bool {
        let lower = text.to_ascii_lowercase();
        let (spots, how) = named(self.kb, text, &lower);
        stands(&without_names(&without_names(&lower, &spots), &how)) == Some(false)
    }

    /// What is asked of the right side of "imply", if the left side supposes
    /// `given`. "Does breaking RSA give factoring?" is after an algorithm
    /// for it, and "Does breaking LWE break Kyber?" after what Kyber rests on.
    fn outcome(&self, right: &str, given: &[String]) -> Option<Read> {
        if let Some(goal) = self.goal(right, !given.iter().any(|h| h.starts_with("fails("))) {
            return Some(Read::whether(goal));
        }
        let scheme = spots(self.kb, right, &right.to_ascii_lowercase()).into_iter().find(Spot::is_scheme)?;
        falls(given).then(|| Read::whether(format!("undermined({})", scheme.id)))
    }

    /// The one thing a piece of text states. An assumption that is only
    /// named is taken to stand, or else to fall.
    fn goal(&self, text: &str, bare: bool) -> Option<String> {
        if let Some(r) = class_relations(self.kb, text).first() {
            return Some(match r {
                Relation::Equal(a, b) => format!("equal({a}, {b})"),
                Relation::Subset(a, b) => format!("subset({a}, {b})"),
                Relation::NotSubset(a, b) => format!("not_subset({a}, {b})"),
            });
        }
        let lower = text.to_ascii_lowercase();
        let (found, how) = named(self.kb, text, &lower);
        if says(&lower, &["collapse", "collapses"]) && found.iter().any(|s| s.id == "ph") {
            // It collapses to what is named, or else to its second level.
            let to = found.iter().find(|s| s.kind == Kind::Class && s.id != "ph");
            return Some(format!("subset(ph, {})", to.map_or("sigma2", |s| &s.id)));
        }
        let x = found.iter().find(|s| s.is_source())?;
        let said = without_names(&without_names(&lower, &found), &how);
        let stands = stands(&said).unwrap_or(bare || x.kind != Kind::Assumption);
        Some(format!("{}({})", if stands { "holds" } else { "fails" }, x.id))
    }

    // ------------------------------------------------------- one concept

    fn about_one(&self, x: &Spot) -> Read {
        let id = &x.id;
        let (before, after) = (&self.lower[..x.start], &self.lower[x.end..]);
        // "Which SNARKs …": the constructions that are one.
        let which = self.asks_which(x);
        // "Does Groth16 give coffee?" does not ask what Groth16 is.
        let explain = || {
            let others =
                self.lower[..x.start].split_whitespace().count() + self.lower[x.end..].split_whitespace().count();
            let asked =
                ["what", "who", "how", "why", "when", "which", "define", "explain", "describe", "tell me", "about"];
            if self.says(&asked) || others <= 1 { Read::explain(id) } else { Read::unknown() }
        };

        if self.says(&["open question", "open questions", "open problem", "open problems"]) {
            return Read::which(vec![format!("concerns(Q, {id})")]);
        }
        let fate = self.says(&["happens to", "happen to", "becomes of", "become of", "about"]);
        if self.supposed && x.is_source() && fate {
            return Read::whether(format!("holds({id})"));
        }
        // "What happens to Kyber if LWE is easy?"
        if self.falls && !self.quantum && x.is_scheme() && fate {
            return Read::whether(format!("undermined({id})"));
        }
        // "Which SNARKs survive?" takes the whole list of what falls.
        if self.falls && !self.quantum && which && stands(&self.said) == Some(true) {
            return Read { intent: Intent::WhatIf, goals: Vec::new(), given: Vec::new() };
        }
        // "Which assumptions give collision resistance?" is a question about
        // the primitive that has it, and "Does IND-CPA imply it?" is not.
        const BUILT: [&str; 21] = [
            "assumption",
            "assumptions",
            "primitive",
            "primitives",
            "construction",
            "constructions",
            "construct",
            "build",
            "built",
            "get",
            "obtain",
            "give",
            "gives",
            "yield",
            "yields",
            "need for",
            "needed for",
            "enough for",
            "possible",
            "exist",
            "exists",
        ];
        const COMPARED: [&str; 8] =
            ["imply", "implies", "stronger", "weaker", "equivalent", "separated", "notion", "notions"];
        if !self.says(&COMPARED)
            && let Some(read) = self.having(&[x])
        {
            return read;
        }
        if x.kind == Kind::Notion && self.says(&BUILT) && !self.says(&COMPARED) {
            let of = self.primitive(x);
            if self.kb.concept(&of).is_some_and(|c| c.kind == Kind::Primitive) {
                return self.about_one(&Spot { id: of, kind: Kind::Primitive, ..x.clone() });
            }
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
        }
        // Whether a primitive is safe, or needs a setup, depends on the
        // construction.
        // "If quantum computers exist, do SNARKs?" asks for those that do.
        let instance = |t: &Term| t.args().get(1) == Some(&Term::sym(id));
        let listed = || which || self.kb.base().facts_of("achieves", 2).any(instance);
        if x.kind == Kind::Primitive && (!self.quantum || listed()) {
            // "Is FHE malleable?"
            if let Some(said) = trait_of(&self.said, id).filter(|t| !which && self.kb_holds(t)) {
                return Read::whether(said);
            }
            if let Some(read) = self.could_be(x).filter(|_| !which && !self.says(&["which", "what", "list"])) {
                return read;
            }
            let Some(mut conditions) = self.conditions(x) else { return Read::unknown() };
            conditions.extend(self.standing("C").filter(|_| which));
            if !conditions.is_empty() {
                return self.constructions(x, conditions);
            }
        }
        if let Some(safe) = self.quantum_safe().filter(|_| !self.quantum || x.is_scheme() || x.kind == Kind::Assumption)
        {
            return Read::whether(if safe {
                format!("pq_plausible({id})")
            } else if x.is_scheme() {
                format!("quantum_vulnerable({id})")
            } else {
                format!("broken_by_quantum({id})")
            });
        }
        if self.says(&SETUP) && x.is_scheme() {
            return if self.says(&["transparent"]) {
                Read::whether(format!("setup({id}, transparent)"))
            } else {
                Read::which(vec![format!("setup({id}, S)")])
            };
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
            // "Is ElGamal homomorphic?", "In what way is Paillier homomorphic?"
            if let Some(said) = trait_of(&self.said, id) {
                let way = open && said.starts_with("is_homomorphic(");
                return if way { Read::which(vec![format!("homomorphic({id}, K)")]) } else { Read::whether(said) };
            }
            // "What security properties does Groth16 have?"
            let notions = ["notion", "notions", "property", "properties", "what security", "which security"];
            let has = says(after, &["achieve", "satisfy", "have", "provide", "offer", "guarantee"]);
            if open && (self.says(&notions) && (has || !self.says(&["security"])) || not && has) {
                return Read::which(vec![format!("{}({id}, N)", if not { "lacks" } else { "has_notion" })]);
            }
            let sound = format!("has_notion({id}, soundness)");
            if self.says(&["sound"]) && !open && self.kb_holds(&sound) {
                return Read::whether(sound);
            }
            // "Is textbook RSA secure?"
            if self.insecure(id) && !open && self.says(&["secure", "security", "insecure", "safe", "broken"]) {
                let fails = stands(&self.said) == Some(false);
                return Read::whether(format!("{}({id}, ind_cpa)", if fails { "lacks" } else { "has_notion" }));
            }
            let names_model = self.says(&["model", "models", "proven", "proved", "prove"]);
            // "What uses KZG?", not "What does KZG use?".
            let used = says(before, &takes) || says(before, &["build on", "built on", "built from", "builds on"]);
            if open && used && !says(after, &takes) && !says(before, &assumptions) {
                return Read::which(vec![format!("depends_on(C, {id})")]);
            }
            if names_model {
                return Read::which(vec![format!("proved_in({id}, M)")]);
            }
            if self.says(&["secure", "sound", "security"]) {
                // What its proof assumes and the model it is in, as far as
                // they are on record.
                let mut goals = Vec::new();
                goals.extend(self.on_record("relies_on", id).then(|| format!("relies_on({id}, A)")));
                goals.extend(self.on_record("proved_in", id).then(|| format!("proved_in({id}, M)")));
                if goals.is_empty() {
                    let has = self.on_record("has_notion", id);
                    goals.push(if has { format!("has_notion({id}, N)") } else { format!("relies_on({id}, A)") });
                }
                return Read::which(goals);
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
            // "Can a CCA secure scheme be malleable?"
            if let Some(read) = self.could_be(x).filter(|_| !open) {
                return read;
            }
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
        let black_box = self.black_box();
        let implies = if black_box { "implies_bb" } else { "implies" };
        if x.kind == Kind::Model && open {
            // "What can be built in the generic group model?"
            let within = last_word(before, &["the", "a", "an"]).is_some_and(|w| ["in", "under", "with"].contains(&w));
            let proven = self.says(&["secure", "security", "proven", "proved", "proof", "proofs"]);
            // Of an oracle it is known what it gives, of the other models
            // what is proven in them, and not what is not.
            let oracle = self.primitive(x) == "random_oracle";
            if not && (proven || !oracle) {
                return Read::unknown();
            }
            if proven || within && self.says(&["scheme", "schemes", "protocol", "protocols", "system", "systems"]) {
                let model = if id == "random_oracle" { "rom" } else { id };
                return Read::which(vec![format!("proved_in(C, {model})")]);
            }
            if within || says(after, &gives) {
                return Read::which(vec![match (oracle, not) {
                    (true, true) => "bb_separated(random_oracle, Y)".into(),
                    (true, false) => format!("{implies}(random_oracle, Y)"),
                    (false, _) => format!("proved_in(C, {id})"),
                }]);
            }
        }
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
        // "What does witness encryption follow from?"
        let follows = says(after, &["follow from", "follows from"]);
        let consequence = says(after, &gives) && !follows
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
        // "Is there FHE from standard assumptions?"
        let from_any = ["standard assumption", "standard assumptions", "any assumption", "some assumption"];
        if says(after, &from_any) {
            return Read::which(vec![format!("{implies}(Y, {id})"), "kind(Y, assumption)".into()]);
        }
        // The weakest assumption is one that is necessary, too.
        if self.says(&["weakest", "minimal", "minimum", "necessary and sufficient"]) {
            let same = |t: &Term| {
                let known = |a: &Term| {
                    let of = |id: &str| self.kb.concept(id).map(|c| c.kind);
                    matches!(a, Term::Sym(s) if matches!(of(s), Some(Kind::Primitive | Kind::Assumption)))
                };
                t.args().first() == Some(&Term::sym(id)) && t.args().get(1).is_some_and(known)
            };
            return Read::which(if self.kb.base().facts_of("equivalent", 2).any(same) {
                vec![format!("equivalent({id}, Y)")]
            } else {
                vec![format!("{implies}(Y, {id})"), "kind(Y, assumption)".into()]
            });
        }
        // Of an assumption, the constructions that rely on it are on record,
        // or at least what follows from it.
        let on_it = |t: &Term| t.args().get(1) == Some(&Term::sym(id));
        let on_record = x.kind != Kind::Assumption || self.kb.base().facts_of("relies_on", 2).any(on_it);
        let relies = ["rely", "relies", "rest", "rests", "depend", "depends"];
        if open && x.kind == Kind::Assumption && says(before, &relies) && kind("Y").is_none() && on_record {
            return Read::which(vec![format!("relies_on(C, {id})")]);
        }
        if (open && says(before, &schemes) || self.says(&instances)) && on_record {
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
        // "Is LWE easy?", "Are there one-way functions?"
        let there = ["can we", "is there", "are there", "do we have", "do we know", "could there be", "can there be"];
        let told = ["why", "when", "tell me", "explain", "describe", "define"];
        let said = stands(&self.said);
        let whether = !open && !self.says(&told) && (self.supposed || said.is_some() || self.says(&there));
        if whether || self.says(&["exist", "exists"]) && !self.says(&["what", "how"]) {
            return Read::whether(format!("{}({id})", if said.unwrap_or(true) { "holds" } else { "fails" }));
        }
        explain()
    }

    /// "Which constructions are zero-knowledge?", "What achieves it?", "Which
    /// schemes are IND-CPA but not IND-CCA2 secure?": those that have some
    /// notions and lack others. None if something else is asked.
    fn having(&self, notions: &[&Spot]) -> Option<Read> {
        const HAS: [&str; 4] = ["achieve", "achieves", "satisfy", "satisfies"];
        const SCHEMES: [&str; 8] =
            ["schemes", "constructions", "systems", "cryptosystems", "protocols", "arguments", "proofs", "snarks"];
        const OTHERS: [&str; 4] = ["assumption", "assumptions", "primitive", "primitives"];
        let first = notions.first()?;
        let before = &self.lower[..first.start];
        let schemes = says(before, &SCHEMES);
        if !self.says(&["which", "what", "list"])
            || !notions.iter().all(|n| n.kind == Kind::Notion)
            || !schemes && !says(before, &HAS)
            || says(before, &OTHERS)
        {
            return None;
        }
        let mut goals = Vec::new();
        let mut from = 0;
        for n in notions {
            let said = &self.lower[from..n.start];
            let predicate = if negated(said) { "lacks" } else { "has_notion" };
            // Of what is on record for none, nothing is known; and one or the
            // other is no list of Kurt's.
            if !self.recorded(predicate, &n.id) || from > 0 && says(said, &["or"]) {
                return Some(Read::unknown());
            }
            goals.push(format!("{predicate}(C, {})", n.id));
            from = n.end;
        }
        goals.extend(schemes.then(|| "kind(C, construction)".to_string()));
        Some(Read::which(goals))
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

    /// "Lamport's signature" names the scheme, and asks for no signatures. So
    /// does the last word of "the Lamport signature is", but not that of "Are
    /// Bulletproofs NIZKs?"
    fn is_own_name(&self, s: &Spot) -> bool {
        const SAYS: [&str; 14] = [
            "secure", "safe", "broken", "proven", "sound", "is", "are", "does", "do", "rest", "rests", "rely",
            "relies", "based",
        ];
        let named_for = |c: &Spot| match self.lower.get(c.end..s.start).map(str::trim) {
            Some("'s" | "’s") => true,
            Some("") => says_first(&self.lower[s.end..], &SAYS),
            _ => false,
        };
        s.kind == Kind::Primitive && self.spots.iter().any(|c| c.is_scheme() && named_for(c))
    }

    /// Whether something of the kind is known of a construction.
    fn on_record(&self, predicate: &str, scheme: &str) -> bool {
        self.kb.base().facts_of(predicate, 2).any(|t| t.args().first() == Some(&Term::sym(scheme)))
    }

    /// Whether anything is known to be so with `what` at the other end.
    fn recorded(&self, predicate: &str, what: &str) -> bool {
        self.kb.base().facts_of(predicate, 2).any(|t| t.args().get(1) == Some(&Term::sym(what)))
    }

    fn kb_holds(&self, goal: &str) -> bool {
        Term::parse(goal).is_ok_and(|t| self.kb.holds(&t))
    }

    /// Whether an encryption scheme does not even hide what it encrypts from
    /// those who only encrypt.
    fn insecure(&self, scheme: &str) -> bool {
        self.kb.holds(&atom("lacks", &[scheme, "ind_cpa"]))
    }

    /// That a scheme is what is named, for a primitive, or has it, for a
    /// notion of security.
    fn attains(&self, scheme: &str, s: &Spot) -> String {
        let (id, of) = (s.id.as_str(), self.primitive(s));
        let proves = || ["snarg", "nizk_np"].iter().any(|p| self.kb.holds(&atom("achieves", &[scheme, p])));
        // Of a proof, that nobody can make another one from it.
        if id == "nm_cpa" && proves() {
            format!("has_notion({scheme}, simulation_extractability)")
        } else if s.kind == Kind::Notion && (of == id || self.recorded("has_notion", id)) {
            format!("has_notion({scheme}, {id})")
        } else if let Some(n) = self.notions_of(id).first().filter(|_| ["pke", "pke_cca"].contains(&id))
            && self.kb.holds(&atom("tagged", &[scheme, "symmetric"]))
            && !says(&self.lower[s.start..s.end], &["public", "public-key", "pke"])
        {
            // "Is GCM a CCA-secure encryption scheme?" It has no public key.
            format!("has_notion({scheme}, {n})")
        } else {
            format!("achieves({scheme}, {of})")
        }
    }

    /// The same denied: that it is known not to be so.
    fn fails_to_attain(&self, scheme: &str, s: &Spot) -> String {
        let goal = self.attains(scheme, s);
        let known = Term::parse(&goal).ok().and_then(|g| denial(self.kb.base(), &g));
        known.map_or_else(
            || goal.replacen("has_notion(", "lacks(", 1).replacen("achieves(", "lacks(", 1),
            |t| t.pretty(),
        )
    }

    // ------------------------------------------------- one scheme, and what
    //                                                   is said of it

    /// "Is RSA-OAEP CCA secure under RSA in the random oracle model?" names
    /// what a scheme is to achieve, what is supposed for it, and where its
    /// proof is. That it achieves something says nothing yet of the
    /// assumption: the proof of ElGamal takes DDH, and CDH is not enough.
    /// None if the question is about something else.
    fn about_scheme(&self, spots: &[&Spot]) -> Option<Read> {
        const RESTS: [&str; 20] = [
            "rely",
            "relies",
            "rest",
            "rests",
            "depend",
            "depends",
            "need",
            "needs",
            "needed",
            "require",
            "requires",
            "required",
            "necessary",
            "based",
            "assume",
            "assumes",
            "use",
            "uses",
            "using",
            "built",
        ];
        const SUPPOSES: [&str; 9] =
            ["under", "from", "assuming", "given", "if", "supposing", "provided", "based on", "relying on"];
        const SUFFICES: [&str; 14] = [
            "suffice",
            "suffices",
            "enough",
            "sufficient",
            "imply",
            "implies",
            "give",
            "gives",
            "yield",
            "yields",
            "make",
            "makes",
            "guarantee",
            "guarantees",
        ];
        let mut schemes = spots.iter().filter(|s| s.is_scheme());
        let (Some(c), None) = (schemes.next(), schemes.next()) else { return None };
        let id = c.id.as_str();
        let elsewhere = ["formalis*", "formaliz*", "verified", "machine-checked", "instead", "better", "worse", "than"];
        if self.says(&SETUP) || self.says(&elsewhere) || !self.quantum && self.says(&QUANTUM) {
            return None;
        }

        let mut achieves: Vec<String> = Vec::new();
        let mut sources: Vec<&Spot> = Vec::new();
        let mut models: Vec<&str> = Vec::new();
        for (i, s) in spots.iter().enumerate() {
            let before = &self.lower[i.checked_sub(1).map_or(0, |p| spots[p].end)..s.start];
            let next = spots.get(i + 1);
            let after = &self.lower[s.end..next.map_or(self.lower.len(), |n| n.start)];
            match s.kind {
                _ if s.is_scheme() || self.is_own_name(s) => {}
                Kind::Model => models.push(if s.id == "random_oracle" { "rom" } else { &s.id }),
                Kind::Assumption => sources.push(s),
                Kind::Primitive
                    if says(before, &SUPPOSES) || next.is_some_and(|n| n.id == c.id) && says(after, &SUFFICES) =>
                {
                    sources.push(s);
                }
                // That is said of an assumption, and told to be left out.
                Kind::Notion if s.id == "falsifiability" => {}
                Kind::Primitive | Kind::Notion => {
                    // "Is ElGamal IND-CPA but not IND-CCA2 secure?"
                    let goal = if negated(before) { self.fails_to_attain(id, s) } else { self.attains(id, s) };
                    if !achieves.contains(&goal) {
                        achieves.push(goal);
                    }
                }
                _ => return None,
            }
        }
        // "Is Paillier homomorphic and IND-CPA secure?"
        achieves.extend(trait_of(&self.said, id).filter(|_| !achieves.is_empty()));
        // What a scheme lacks it lacks whatever is assumed: "Why is ElGamal
        // not CCA secure?"
        let asks_whether = !self.says(&["what", "which", "who", "where", "when"]);
        if asks_whether && achieves.iter().any(|g| g.starts_with("lacks(")) {
            return Some(Read { intent: Intent::Whether, goals: achieves, given: Vec::new() });
        }
        // "Is textbook RSA secure under the RSA assumption?" Not even against
        // those who only encrypt.
        if asks_whether && achieves.is_empty() && self.says(&["secure"]) && self.insecure(id) {
            achieves.push(format!("has_notion({id}, ind_cpa)"));
        }
        let achieved = !achieves.is_empty();
        let achieves = achieves.into_iter();
        let within = models.iter().map(|m| format!("proved_in({id}, {m})"));

        // "What does the IND-CPA security of ElGamal rely on?", but not
        // "Which schemes rely on ElGamal?".
        let secure = self.says(&["secure", "security", "sound", "soundness"]);
        let rests = self.says(&RESTS);
        if self.says(&["what", "which", "who", "where", "when"]) {
            let asked_for = ["assumption", "assumptions", "hypothesis", "hypotheses", "when"];
            let articles = ["the", "a", "an", "on", "upon", "from"];
            let is_used = last_word(&self.lower[..c.start], &articles).is_some_and(|w| RESTS.contains(&w));
            let wanted = self.says(&asked_for) || rests && (secure || achieved);
            // "… and in which models are they proven secure?"
            let model = (models.is_empty() && self.says(&["model", "models"])).then(|| format!("proved_in({id}, M)"));
            return (sources.is_empty() && wanted && !is_used).then(|| {
                let goals = [format!("relies_on({id}, A)")].into_iter().chain(achieves).chain(within).chain(model);
                Read::which(goals.collect())
            });
        }

        // "Is ElGamal secure based on DDH?" supposes it, and "Is ElGamal
        // based on DDH?" asks whether it does.
        let (holds, fails) = (self.says(&["assumption that holds"]), self.says(&["assumption that fails"]));
        let supposed = self.supposed
            || holds
            || fails
            || !sources.is_empty() && (secure && says(&self.lower, &SUPPOSES) || !rests);
        if !supposed {
            // Of two concepts, the words between them tell more.
            let goals: Vec<String> =
                sources.iter().map(|s| format!("relies_on({id}, {})", s.id)).chain(achieves).chain(within).collect();
            return (goals.len() > 1).then(|| Read { intent: Intent::Whether, goals, given: Vec::new() });
        }
        if self.quantum {
            let safe = self.quantum_safe().or_else(|| achieved.then_some(true))?;
            return Some(Read::whether(format!("{}({id})", if safe { "pq_plausible" } else { "quantum_vulnerable" })));
        }
        let standing = stands(&self.said);
        if !achieved && !holds && standing.is_none() && !secure && sources.is_empty() {
            return None;
        }
        let given: Vec<String> = sources.iter().map(|s| format!("holds({})", s.id)).collect();
        if standing == Some(false) {
            return Some(Read::whether(format!("undermined({id})")).given(given));
        }
        // Where no assumption is on record, there is none to go by.
        let known = self.on_record("relies_on", id);
        let grounded = known.then(|| format!("grounded({id})"));
        let goals: Vec<String> = achieves.chain(grounded).chain(within).collect();
        let given = if known { given } else { Vec::new() };
        (!goals.is_empty()).then_some(Read { intent: Intent::Whether, goals, given })
    }

    // -------------------------------------------------- two concepts or more

    fn about_many(&self, spots: &[&Spot]) -> Read {
        let first = spots[0];
        let gap = |i: usize| &self.lower[spots[i - 1].end..spots[i].start];
        let tail = &self.lower[spots[spots.len() - 1].end..];
        if let Some(read) = self.having(spots) {
            return read;
        }
        if let [a, b] = spots
            && let Some(read) = self.always(a, b)
        {
            return read;
        }
        if says(tail, &["equivalent", "the same", "equal", "coincide", "related"]) && !says(tail, &["related to"]) {
            return self.same(first, spots[1]);
        }
        if let [x, class] = spots
            && let Some(stands) = solved(x, class, gap(1))
        {
            return Read::whether(match class.id.as_str() {
                "bqp" if !stands => format!("broken_by_quantum({})", x.id),
                "bqp" => format!("pq_plausible({})", x.id),
                _ if stands => format!("holds({})", x.id),
                _ => format!("fails({})", x.id),
            });
        }
        // "Which of DDH and CDH is stronger?"
        let ranks = self.says(&["stronger", "weaker", "harder", "easier"]) && !self.says(&["than"]);
        if spots.len() == 2 && (ranks || self.says(&["difference", "differ", "differs", "compare"])) {
            return self.stronger(first, spots[1]);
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
            // "Which commitments are both hiding and binding?" is a list.
            let lists = self.asks_which(first)
                && spots[1..].iter().all(|s| s.kind == Kind::Notion)
                && !(2..spots.len()).any(|i| says(gap(i), &["or"]));
            if alike(Spot::is_scheme) || !lists && !compares && (listed || alike(|s| s.kind == Kind::Notion)) {
                return Read::unknown();
            }
        }
        let (left, right) = spots.split_at(at);
        // What is said last of the two: "need no setup and rely on DL".
        let link = split_conjunction(gap(at)).pop().unwrap_or_default();
        let of_notion = spots[at].kind == Kind::Notion;
        if self.asks_which(first) && !of_notion && (negated(&link) || says(&link, &["avoid", "other than"]))
            || says(&link, &["without"])
        {
            // Those that do not are not on record.
            return Read::unknown();
        }
        if self.asks_which(first) {
            let Some(conditions) = self.conditions(first) else { return Read::unknown() };
            let mut of = first.id.clone();
            let mut goals = Vec::new();
            for (i, n) in spots.iter().enumerate().filter(|(_, s)| s.kind == Kind::Notion) {
                // "Which encryption schemes are not CCA secure?" Of what is
                // on record for none, nothing is known.
                let predicate = if i > 0 && negated(gap(i)) { "lacks" } else { "has_notion" };
                match self.refined(first, n).filter(|_| predicate == "has_notion") {
                    Some(refined) => of = refined,
                    None if self.recorded(predicate, &n.id) => goals.push(format!("{predicate}(C, {})", n.id)),
                    None => return Read::unknown(),
                }
            }
            goals.insert(0, format!("achieves(C, {of})"));
            let mut given = Vec::new();
            // "Which SNARKs rely on the discrete logarithm?", and "Which
            // signature schemes are secure under DDH in the ROM?" What a
            // proof relies on and what is enough for it are two things.
            let enough = says(&link, &["under", "assuming", "given", "secure"]);
            let others = if self.says(&["or"]) { &right[..1] } else { right };
            for (i, x) in others.iter().filter(|s| s.kind != Kind::Notion).enumerate() {
                goals.push(match x.kind {
                    _ if x.id == "worst_case_lattice" => "tagged(C, lattice)".into(),
                    _ if x.id == "bilinear_map" => "tagged(C, pairing)".into(),
                    Kind::Assumption if enough => {
                        given.push(format!("holds({})", x.id));
                        "grounded(C)".into()
                    }
                    Kind::Assumption => format!("relies_on(C, {})", x.id),
                    Kind::Model if x.id == "random_oracle" => "proved_in(C, rom)".into(),
                    Kind::Model => format!("proved_in(C, {})", x.id),
                    Kind::Primitive if only(&link, "are is that which also be a an the both") => {
                        format!("achieves(C, {})", x.id)
                    }
                    Kind::Construction | Kind::Protocol | Kind::Primitive => format!("depends_on(C, {})", x.id),
                    _ if i == 0 => return self.gives(first, x, pivot),
                    _ => continue,
                });
            }
            goals.extend(conditions.into_iter().chain(self.standing("C")));
            let mut once: Vec<String> = Vec::new();
            for g in goals {
                if !once.contains(&g) {
                    once.push(g);
                }
            }
            return Read::which(once).given(given);
        }
        match pivot {
            Pivot::Same => self.same(first, right[0]),
            Pivot::Apart => self.apart(first, right[0]),
            Pivot::Gives => self.sources(left, right[0], pivot),
            Pivot::From => self.sources(right, left[0], pivot),
            Pivot::Needs => self.needs(first, right[0]),
        }
    }

    /// "Are SNARKs knowledge sound?" asks whether every one is, "Is every CCA
    /// secure scheme non-malleable?" whether the one follows from the other,
    /// and "Is RSA with some padding CCA secure?" about a scheme that Kurt
    /// does not know. None if the question is about something else.
    fn always(&self, a: &Spot, b: &Spot) -> Option<Read> {
        const ASKS: [&str; 7] = ["is", "are", "can", "could", "must", "do", "does"];
        let (before, gap, tail) = (&self.lower[..a.start], &self.lower[a.end..b.start], &self.lower[b.end..]);
        if b.kind != Kind::Notion || !says_first(&self.lower, &ASKS) && !says_first(&self.lower, &["why"]) {
            return None;
        }
        let plain = only(gap, BETWEEN) && only(tail, AFTER);
        match a.kind {
            Kind::Primitive if plain => Some(self.every(a, b, negated(gap))),
            Kind::Notion
                if plain && (says(before, &["every", "all", "any", "each", "a", "an"]) || !gap.trim().is_empty()) =>
            {
                let predicate = if negated(gap) { "notion_separated" } else { "notion_implies" };
                Some(Read::whether(format!("{predicate}({}, {})", a.id, b.id)))
            }
            Kind::Assumption if !only(gap, BETWEEN) && pivot(&gap.replace(" with ", " ")).is_none() => {
                Some(Read::unknown())
            }
            _ => None,
        }
    }

    /// Whether every instance of a primitive has a notion. Where it is known
    /// that some do and others need not, the question is after those that do,
    /// or after the notion that the primitive is defined by.
    fn every(&self, a: &Spot, b: &Spot, denied: bool) -> Read {
        let said = |predicate: &str, x: &str| format!("{predicate}({x}, {})", b.id);
        let predicate = if denied { "lacks" } else { "has_notion" };
        let settled = ["has_notion", "lacks"].iter().any(|p| self.kb_holds(&said(p, &a.id)));
        if settled || denied {
            return Read::whether(said(predicate, &a.id));
        }
        let could = says_first(&self.lower, &["can", "could"]);
        let all = self.says(&["every", "all", "always", "necessarily", "automatically"]);
        // Signatures are what is EUF-CMA; SNARKs are knowledge sound, and more.
        let is_all = |n: &String| self.primitive(&Spot { id: n.clone(), kind: Kind::Notion, ..b.clone() }) == a.id;
        let notions = self.notions_of(&a.id);
        let apart = |n: &&String| self.kb_holds(&said("notion_separated", n));
        if let Some(n) = notions.iter().filter(|n| !could && (all || is_all(n))).find(apart) {
            return Read::whether(said("notion_implies", n));
        }
        let list = vec![format!("achieves(C, {})", a.id), said("has_notion", "C")];
        if self.has_answers(&list) { Read::which(list) } else { Read::whether(said(predicate, &a.id)) }
    }

    /// "Can CCA-secure encryption be homomorphic?", "Can signatures be
    /// malleable?": what the security of `x` says of a trait. None if it says
    /// nothing.
    fn could_be(&self, x: &Spot) -> Option<Read> {
        let said = trait_of(&self.said, "C")?;
        let denied = negated(&self.said);
        let notions = if x.kind == Kind::Notion { vec![x.id.clone()] } else { self.notions_of(&x.id) };
        if said.starts_with("malleable(") {
            let without = ["nm_cpa", "suf_cma", "simulation_extractability"];
            let could = says_first(&self.lower, &["can", "could"]);
            let settled = |p: &str, n: &str, w: &str| self.kb_holds(&format!("{p}({n}, {w})"));
            let mut pairs = notions.iter().flat_map(|n| without.iter().map(move |w| (n, *w))).filter(|(n, w)| n != w);
            let (n, w) =
                pairs.find(|(n, w)| settled("notion_implies", n, w) || could && settled("notion_separated", n, w))?;
            let predicate = if denied { "notion_implies" } else { "notion_separated" };
            return Some(Read::whether(format!("{predicate}({n}, {w})")));
        }
        // What has the trait, and is known not to be secure in this sense.
        let with = if said.starts_with("deterministic(") { "det_pke" } else { "fhe" };
        let of_the_kind = |id: &str| {
            let tagged = |tag: &str| self.kb.holds(&atom("tagged", &[id, tag]));
            x.kind == Kind::Notion || tagged("encryption") && !tagged("symmetric")
        };
        let lacks = |n: &&String| self.kb_holds(&format!("lacks({with}, {n})"));
        let n = notions.iter().filter(|_| of_the_kind(&x.id)).find(lacks)?;
        Some(Read::whether(format!("{}({with}, {n})", if denied { "lacks" } else { "has_notion" })))
    }

    /// The notions that a primitive has by definition.
    fn notions_of(&self, primitive: &str) -> Vec<String> {
        let of = Term::sym(primitive);
        let has = self.kb.base().facts_of("has_notion", 2).filter(|t| t.args().first() == Some(&of));
        has.map(|t| t.args()[1].pretty()).collect()
    }

    /// Whether anything answers a query.
    fn has_answers(&self, goals: &[String]) -> bool {
        let goals: Option<Vec<Term>> = goals.iter().map(|g| Term::parse(g).ok()).collect();
        goals.is_some_and(|g| !self.kb.base().query(&g, 1).is_empty())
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
                self.attains(x, b)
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
            (Kind::Construction | Kind::Protocol, Kind::Notion) => self.attains(x, b),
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

    /// How two compare: by what is known to follow from which.
    fn stronger(&self, a: &Spot, b: &Spot) -> Read {
        let (predicate, x, y) = match (a.kind, b.kind) {
            (Kind::Class, Kind::Class) => ("subset", a.id.clone(), b.id.clone()),
            (Kind::Notion, Kind::Notion) => ("notion_implies", a.id.clone(), b.id.clone()),
            _ if a.is_scheme() || b.is_scheme() => return Read::unknown(),
            _ => ("implies", self.primitive(a), self.primitive(b)),
        };
        let there = self.kb.holds(&atom(predicate, &[&x, &y]));
        let back = self.kb.holds(&atom(predicate, &[&y, &x]));
        match (there, back) {
            (true, true) => self.same(a, b),
            (false, true) => Read::whether(format!("{predicate}({y}, {x})")),
            _ => Read::whether(format!("{predicate}({x}, {y})")),
        }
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

    /// The primitive with the security of the notion: public-key encryption
    /// that is IND-CCA2 secure.
    fn refined(&self, x: &Spot, notion: &Spot) -> Option<String> {
        let is = |c: &&crate::Concept| c.refines.as_ref().is_some_and(|r| r.notion == notion.id && r.base == x.id);
        let refined = self.kb.concepts().iter().find(is).map(|c| c.id.clone());
        refined.or_else(|| (self.primitive(notion) == x.id).then(|| x.id.clone()))
    }

    fn black_box(&self) -> bool {
        self.says(&["black-box", "black box", "blackbox"])
    }
}

/// What the words between two concepts say about them.
fn pivot(gap: &str) -> Option<Pivot> {
    const SAME: [&str; 12] = [
        "equivalent",
        "the same as",
        "iff",
        "⇔",
        "<=>",
        "equal to",
        "necessary and sufficient",
        "minimal assumption",
        "minimal assumptions",
        "weakest assumption",
        "weakest assumptions",
        "minimal for",
    ];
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
    // Whoever solves the harder problem solves the other.
    const FROM: [&str; 16] = [
        "from",
        "based on",
        "using",
        "out of",
        "implied by",
        "as hard as",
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
    const GIVES: [&str; 36] = [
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
    // "CDH is a weaker assumption than DDH", which gives it.
    if says(gap, &["than"]) {
        let no = says(gap, &["no"]);
        if says(gap, &["weaker", "harder"]) {
            return Some(if no { Pivot::Gives } else { Pivot::From });
        }
        if says(gap, &["stronger", "easier"]) {
            return Some(if no { Pivot::From } else { Pivot::Gives });
        }
    }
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

/// Whether a text has no words but these.
fn only(text: &str, words: &str) -> bool {
    text.split(|c: char| !c.is_alphanumeric() && c != '\'')
        .all(|w| w.is_empty() || words.split_whitespace().any(|known| known == w))
}

/// Whether a text begins with one of the words.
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

/// Whether a text denies something: "What cannot be built …?", "LWE isn't
/// hard".
fn negated(text: &str) -> bool {
    const NOT: [&str; 13] = [
        "not",
        "no",
        "cannot",
        "never",
        "neither",
        "nor",
        "none",
        "nobody",
        "no one",
        "impossible",
        "separated from",
        "ruled out",
        "unable",
    ];
    says(text, &NOT) || text.split(|c: char| !c.is_alphanumeric() && c != '\'').any(|w| w.ends_with("n't"))
}

/// Whether a statement says that what it names stands, as a primitive that
/// exists and an assumption that holds, or that it falls: "is easy", "an
/// algorithm for it", "there is none". The names are not in the text. None
/// if it says neither.
fn stands(text: &str) -> Option<bool> {
    const SAFE: [&str; 9] =
        ["hard", "secure", "safe", "intractable", "infeasible", "unbroken", "resist*", "withstand*", "survive*"];
    const FALLS: [&str; 22] = [
        "easy",
        "easily",
        "broken",
        "break*",
        "fail*",
        "false",
        "wrong",
        "insecure",
        "unsafe",
        "fall",
        "falls",
        "falling",
        "fell",
        "solv*",
        "solution*",
        "refute*",
        "disprove*",
        "tractable",
        "algorithm*",
        "attack*",
        "invert*",
        "in polynomial time",
    ];
    const STANDS: [&str; 11] = [
        "exist*", "hold", "holds", "holding", "true", "possible", "stand", "stands", "hardness", "security", "there is",
    ];
    let not = negated(text) || says(text, &["without", "non-existence", "nonexistence", "absence", "lack", "lacks"]);
    if says(text, &SAFE) {
        Some(!not)
    } else if says(text, &FALLS) {
        Some(not)
    } else if says(text, &STANDS) {
        Some(!not)
    } else {
        not.then_some(false)
    }
}

/// What a text says of `of` that is no notion of security: that one can
/// compute with its ciphertexts or alter them, or that it takes no randomness.
fn trait_of(text: &str, of: &str) -> Option<String> {
    if says(text, &["homomorphic", "homomorphism", "homomorphically"]) {
        let kind = HOMOMORPHIC.iter().find(|(words, _)| says(text, words));
        return Some(match kind {
            Some((_, kind)) => format!("homomorphic({of}, {kind})"),
            None => format!("is_homomorphic({of})"),
        });
    }
    if says(text, &["malleable", "malleability"]) {
        return Some(format!("malleable({of})"));
    }
    says(text, &["deterministic"]).then(|| format!("deterministic({of})"))
}

/// A primitive and a notion that it is known not to have, whichever comes
/// first: homomorphic encryption and IND-CCA2.
fn never(kb: &KnowledgeBase, a: &Spot, b: &Spot) -> Option<(String, String)> {
    let (p, n) = match (a.kind, b.kind) {
        (Kind::Notion, Kind::Primitive) => (b, a),
        (Kind::Primitive, Kind::Primitive | Kind::Notion) => (a, b),
        _ => return None,
    };
    kb.holds(&atom("lacks", &[&p.id, &n.id])).then(|| (p.id.clone(), n.id.clone()))
}

/// The classes whose problems are easy.
const EASY: [&str; 4] = ["p", "zpp", "rp", "bpp"];

/// "Factoring is in BPP": whether that says that the assumption stands. None
/// if nothing of the kind is said between the two.
fn solved(x: &Spot, class: &Spot, gap: &str) -> Option<bool> {
    let easy = class.id == "bqp" || EASY.contains(&class.id.as_str());
    (x.kind == Kind::Assumption && class.kind == Kind::Class && easy && says(gap, &["in", "inside", "∈"]))
        .then(|| negated(gap))
}

/// Whether something falls by what is supposed: "LWE is easy", "P = NP",
/// "there are quantum computers".
fn falls(given: &[String]) -> bool {
    let easy = |class: &Term| EASY.iter().any(|c| *class == Term::sym(c));
    given.iter().filter_map(|h| Term::parse(h).ok()).any(|h| match (h.functor(), h.args()) {
        (Some(("fails", 1) | ("quantum_adversary", 0)), _) => true,
        (Some(("subset" | "member", 2)), [_, class]) => easy(class),
        _ => false,
    })
}

/// Whether a text about quantum computers is after what resists them: "are
/// post-quantum", "are not broken by quantum computers".
fn asks_for_safe(text: &str) -> bool {
    says(text, &QUANTUM_SAFE) != negated(text)
}

/// The sort of setup a text speaks of.
fn setup(text: &str) -> &'static str {
    let none = says(text, &["transparent", "no setup", "without setup", "without a setup"]);
    if none || says(text, &["trusted"]) && (negated(text) || says(text, &["without"])) {
        "transparent"
    } else if says(text, &["universal"]) {
        "universal"
    } else if says(text, &["circuit-specific"]) {
        "circuit_specific"
    } else {
        "S"
    }
}

/// The text with spaces in place of names, at the same offsets: what is said
/// of them.
fn without_names(lower: &str, names: &[Spot]) -> String {
    let mut out = lower.to_string();
    for s in names {
        out.replace_range(s.start..s.end, &" ".repeat(s.end - s.start));
    }
    out
}

/// A question that begins with a denial, or adds "or not", as the question
/// without it: "Isn't LWE hard?" asks whether it is.
fn asked_plainly(q: &str) -> String {
    let lower = q.to_ascii_lowercase();
    let q = match find(&lower, &["or not"]) {
        Some((at, end)) => format!("{}{}", &q[..at], &q[end..]),
        None => q.to_string(),
    };
    // "Why don't one-way functions give key agreement?" is about their giving
    // it, and what they do not give is another question.
    let (why, q) = q.trim().split_at(if lower.trim_start().starts_with("why ") { 4 } else { 0 });
    let first = q.split_whitespace().next().unwrap_or("");
    let plain = match first.to_ascii_lowercase().as_str() {
        "can't" | "cannot" => "can",
        "won't" => "will",
        w if w.ends_with("n't") => &first[..first.len() - 3],
        _ => first,
    };
    format!("{why}{plain}{}", &q[first.len()..])
}

/// The last word of a text that is none of these.
fn last_word<'t>(text: &'t str, but: &[&str]) -> Option<&'t str> {
    text.split_whitespace().rev().find(|w| !but.contains(w))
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

/// The hypotheses of a question, and what it asks.
fn split_hypotheses(kb: &KnowledgeBase, q: &str) -> (Vec<String>, String) {
    // In Kurt's own words: "…? Assuming: LWE is hard; DDH is easy."
    let (q, listed) = match find(&q.to_ascii_lowercase(), &["assuming:"]) {
        Some((at, end)) if q[..at].trim_end().ends_with('?') => (q[..at].to_string(), &q[end..]),
        Some((_, end)) => (format!("{} {}", &q[..end - 1], &q[end..]), ""),
        None => (q.to_string(), ""),
    };
    const OPENERS: [&str; 11] = [
        "if ",
        "assume ",
        "assuming ",
        "suppose ",
        "supposing ",
        "given that ",
        "given ",
        "provided that ",
        "when ",
        "under ",
        "without ",
    ];
    let q = q.replace(", too", " too").replace(", as well", " as well");
    let parts: Vec<&str> = q.split([',', ';', '?']).map(str::trim).filter(|p| !p.is_empty()).collect();
    let mut hyps: Vec<String> = Vec::new();
    let mut main: Vec<String> = Vec::new();
    // Whether the part before this one ended in a hypothesis.
    let mut supposing = false;
    for (k, p) in parts.iter().enumerate() {
        let lower = p.to_ascii_lowercase();
        let opener = OPENERS.iter().find_map(|o| {
            let begins = |&i: &usize| i == 0 || lower[..i].ends_with(' ');
            let i = lower.match_indices(o).map(|(i, _)| i).find(begins)?;
            opens(kb, p, o, i).then_some((o, i))
        });
        let Some((o, i)) = opener else {
            // "Suppose LWE is hard, and DDH is easy, does PKE exist?", "What
            // if LWE, SIS and DDH are easy?"
            let bare = |m: &String| spots(kb, m, &m.to_ascii_lowercase()).is_empty();
            let what_if = !main.is_empty() && main.iter().all(bare);
            let more = k + 1 < parts.len() || what_if || says_first(&lower, &["and", "but", "while"]);
            match hyps.last_mut().filter(|_| supposing && more && !asks(&lower)) {
                Some(h) => h.push_str(&format!(" and {p}")),
                None => {
                    supposing = false;
                    main.push(p.to_string());
                }
            }
            continue;
        };
        // Everything after the opener is a hypothesis; "then" ends it.
        let tail = &p[i + o.len()..];
        let (h, m) = match tail.to_ascii_lowercase().find(" then ") {
            Some(j) => (&tail[..j], tail[j + 6..].trim()),
            None => (tail, ""),
        };
        if i > 0 {
            main.push(p[..i].to_string());
        }
        hyps.push(if *o == "without " { format!("no {h}") } else { h.to_string() });
        supposing = m.is_empty();
        if !m.is_empty() {
            main.push(m.to_string());
        }
    }
    let listed = listed.split(';').map(|h| h.trim().trim_end_matches('.').to_string());
    hyps.extend(listed.filter(|h| !h.is_empty()));
    (hyps, main.join(", "))
}

/// Whether a hypothesis begins with this word, which is at `i`.
fn opens(kb: &KnowledgeBase, part: &str, opener: &str, i: usize) -> bool {
    let lower = part.to_ascii_lowercase();
    let (before, tail) = (&lower[..i], &lower[i + opener.len()..]);
    match opener {
        // "Is Groth16 secure under q-DLOG?" asks about Groth16, "Which
        // signatures are secure under RSA?" for those that rest on it, and
        // "closed under complement" assumes nothing.
        "under " => {
            if says_first(tail, &["which", "what"]) {
                return false;
            }
            let named = spots(kb, &part[..i], before);
            let which = says_first(before, &["which", "what"]) && named.iter().any(|x| x.kind == Kind::Primitive);
            // "Is RSA secure under chosen-ciphertext attacks?" names what is
            // done to it.
            let attack = spots(kb, &part[i + opener.len()..], tail).first().is_some_and(|x| x.kind == Kind::Notion);
            !says_last(before, &["closed"]) && !which && !attack && !named.iter().any(Spot::is_scheme)
        }
        // "Do signatures assume one-way functions?", "What do we need to
        // assume for signatures?"
        "assume " | "suppose " if says_first(tail, &["for", "to", "in", "about"]) => false,
        "assume " | "suppose " => {
            let we = ["we", "i", "you", "us", "let's", "and", "but", "now", "then", "to", "please"];
            before.is_empty() || says_last(before, &we)
        }
        // "When was RSA invented?"
        "when " => !asks(tail),
        // "Can we have signatures without one-way functions?" asks what is
        // left if there are none, and "without pairings" is no such question.
        "without " => {
            let named = spots(kb, &part[i + opener.len()..], tail);
            named.first().is_some_and(|x| {
                x.id != "bilinear_map"
                    && matches!(x.kind, Kind::Primitive | Kind::Assumption)
                    && tail[..x.start].split_whitespace().count() <= 3
            })
        }
        _ => true,
    }
}

/// Whether a part of a question, in lower case, begins as a question does.
fn asks(part: &str) -> bool {
    const ASKS: [&str; 38] = [
        "what", "which", "who", "whom", "whose", "how", "why", "when", "where", "is", "are", "was", "were", "am", "be",
        "do", "does", "did", "can", "could", "will", "would", "shall", "should", "may", "might", "must", "has", "have",
        "had", "then", "in", "from", "tell", "list", "name", "show", "explain",
    ];
    let first = part.split_whitespace().find(|w| !["and", "but", "so", "also"].contains(w)).unwrap_or("");
    ASKS.contains(&first) || first.ends_with("n't")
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
/// "key agreement does not exist", "there is an algorithm for LWE" into
/// hypotheses. Several statements may be joined by "and" or "but".
fn parse_statements(kb: &KnowledgeBase, clause: &str) -> Vec<String> {
    let mut classes: Vec<Term> = Vec::new();
    for rel in class_relations(kb, clause) {
        match &rel {
            Relation::Equal(a, b) => classes.extend([atom("subset", &[a, b]), atom("subset", &[b, a])]),
            Relation::Subset(a, b) => classes.push(atom("subset", &[a, b])),
            Relation::NotSubset(a, b) => classes.push(atom("not_subset", &[a, b])),
        }
    }
    // P = NP assumes one inclusion; the other is known.
    if classes.iter().any(|t| !kb.holds(t)) {
        classes.retain(|t| !kb.holds(t));
    }
    let mut out: Vec<String> = classes.iter().map(Term::pretty).collect();
    if says(&clause.to_ascii_lowercase(), &["quantum"]) {
        out.push("quantum_adversary".into());
    }
    let pieces: Vec<Statement> = split_conjunction(clause).iter().map(|p| Statement::read(kb, p)).collect();
    let mut stands: Vec<Option<bool>> = pieces.iter().map(|p| p.stands).collect();
    // "Factoring and DDH are easy" says it of both, and so does "an
    // algorithm for LWE and SIS".
    for i in (1..pieces.len()).rev() {
        if stands[i - 1].is_none() {
            stands[i - 1] = if pieces[i].stands.is_none() { stands[i] } else { pieces[i].after };
        }
    }
    for i in 1..pieces.len() {
        if stands[i].is_none() {
            let same = pieces[i].too || pieces[i - 1].stands.is_none();
            stands[i] = if same { stands[i - 1] } else { pieces[i - 1].before };
        }
    }
    for (piece, stands) in pieces.iter().zip(stands) {
        let predicate = if stands.unwrap_or(true) { "holds" } else { "fails" };
        let named = piece.sources.iter().map(|x| format!("{predicate}({x})"));
        for h in piece.atoms.iter().cloned().chain(named) {
            if !out.contains(&h) {
                out.push(h);
            }
        }
    }
    out
}

/// One statement of several.
struct Statement {
    /// What it states of two things: "SAT is in P".
    atoms: Vec<String>,
    /// What it says to stand or to fall.
    sources: Vec<String>,
    stands: Option<bool>,
    /// The same, by the words before the first name, and after it.
    before: Option<bool>,
    after: Option<bool>,
    /// "… and DDH, too"
    too: bool,
}

impl Statement {
    fn read(kb: &KnowledgeBase, text: &str) -> Statement {
        let lower = text.to_ascii_lowercase();
        let (named, how) = named(kb, text, &lower);
        let said = without_names(&without_names(&lower, &named), &how);
        let sources: Vec<&Spot> = named.iter().filter(|s| s.is_source()).collect();
        let mut out = Statement {
            atoms: Vec::new(),
            sources: sources.iter().map(|s| s.id.clone()).collect(),
            stands: stands(&said),
            before: sources.first().and_then(|s| stands(&said[..s.start])),
            after: sources.first().and_then(|s| stands(&said[s.end..])),
            too: says(&said, &["too", "also", "as well"]),
        };
        for pair in named.windows(2) {
            let (x, class) = (&pair[0], &pair[1]);
            let gap = &said[x.end..class.start];
            if let Some(stands) = solved(x, class, gap) {
                out.stands = Some(stands);
            } else if x.kind == Kind::Problem
                && class.kind == Kind::Class
                && says(gap, &["in", "inside", "∈"])
                && !negated(gap)
            {
                out.atoms.push(format!("member({}, {})", x.id, class.id));
            }
        }
        // "One-way functions give key agreement" says that of neither.
        if let [a, b] = sources[..] {
            let gap = &said[a.end..b.start];
            let and = says(gap, &["with", "under", "using", "given", "assuming"]);
            if let Some(pivot) = pivot(gap).filter(|_| !and) {
                let implies = |x: &Spot, y: &Spot| format!("implies({}, {})", x.id, y.id);
                out.sources.clear();
                out.atoms = match pivot {
                    // That it does not is nothing that Kurt can assume.
                    _ if negated(&said) => Vec::new(),
                    Pivot::Gives | Pivot::Needs => vec![implies(a, b)],
                    Pivot::From => vec![implies(b, a)],
                    Pivot::Same => vec![implies(a, b), implies(b, a)],
                    Pivot::Apart => Vec::new(),
                };
            }
        }
        out
    }
}

/// The construction that a clause says to be broken.
fn broken_scheme(kb: &KnowledgeBase, clause: &str) -> Option<String> {
    let lower = clause.to_ascii_lowercase();
    let (named, how) = named(kb, clause, &lower);
    let falls = stands(&without_names(&without_names(&lower, &named), &how)) == Some(false);
    named.into_iter().find(|s| falls && s.is_scheme()).map(|s| s.id)
}

fn split_conjunction(s: &str) -> Vec<String> {
    // "Neither X nor Y": the second is denied, too.
    let mut parts = vec![s.replace(" nor ", " and nor ")];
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
const SHORT: &[(&str, &str)] = &[
    ("rsa encryption scheme", "textbook_rsa"),
    ("rsa encryption", "textbook_rsa"),
    ("rsa cryptosystem", "textbook_rsa"),
    ("rsa signature", "rsa_fdh"),
    ("rsa signatures", "rsa_fdh"),
    ("pkcs#1", "rsa_pkcs1"),
    ("pkcs #1", "rsa_pkcs1"),
    ("ecb", "ecb_mode"),
    ("cbc", "cbc_mode"),
    ("ctr", "ctr_mode"),
    ("chk", "chk"),
    ("bchk", "chk"),
    ("cca2", "ind_cca2"),
    ("cca1", "ind_cca1"),
    ("cca", "ind_cca2"),
    ("cpa", "ind_cpa"),
    ("succinct", "succinctness"),
    ("bls", "bls_signature"),
    ("fdh", "rsa_fdh"),
    ("full-domain hash", "rsa_fdh"),
    ("full domain hash", "rsa_fdh"),
    ("encryption scheme", "pke"),
    ("encryption schemes", "pke"),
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
    ("lattice assumption", "worst_case_lattice"),
    ("lattice assumptions", "worst_case_lattice"),
    ("obfuscation", "io"),
    ("rsa", "rsa"),
    ("zkstark", "stark"),
    ("zkstarks", "stark"),
    ("folding", "folding_scheme"),
    ("public-key cryptography", "pke"),
    ("public-key scheme", "pke"),
    ("public-key schemes", "pke"),
    ("private-key cryptography", "ske"),
    ("secret-key cryptography", "ske"),
    ("symmetric cryptography", "ske"),
    ("diffie-hellman", "key_agreement"),
    ("diffie–hellman", "key_agreement"),
    ("average-case hardness", "distnp_hard"),
    ("stream cipher", "prg"),
    ("stream ciphers", "prg"),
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
    for m in kb.lexicon().find_typed(text).1 {
        // "CBC-MAC" is one of a sort of its own.
        let in_a_name = lower[..m.start].strip_suffix('-').is_some_and(|b| b.ends_with(char::is_alphanumeric));
        if !in_a_name {
            add(&mut out, &m.concept, m.start, m.end);
        }
    }
    // A capital letter of its own is a class in a question.
    for (start, tok) in tokens(text) {
        if let Some(id) = single_letter_class(&tok) {
            add(&mut out, id, start, start + tok.len());
        }
    }
    for &(word, id) in SHORT {
        // The first one that is no part of a longer name: "Is RSA-OAEP secure
        // under RSA?"
        let mut at = 0;
        let mut places = std::iter::from_fn(|| {
            let (start, end) = find(&lower[at..], &[word])?;
            let place = (at + start, at + end);
            at = place.1;
            Some(place)
        });
        let free = |&(start, end): &(usize, usize)| {
            // Nor "RSA" for "RSA-PSS", or "signatures" for "multi-signatures".
            let whole = !lower[..start].ends_with('-')
                && (!lower[end..].starts_with('-') || lower[end..].starts_with("-based"));
            whole && out.iter().all(|s| end <= s.start || s.end <= start)
        };
        if let Some((start, end)) = places.find(free) {
            // "Searchable encryption schemes" are something else.
            let plain = [
                "which",
                "what",
                "an",
                "any",
                "all",
                "the",
                "some",
                "of",
                "can",
                "do",
                "does",
                "are",
                "is",
                "have",
                "for",
                "from",
                "and",
                "or",
                "give",
                "gives",
                "yield",
                "yields",
                "imply",
                "build",
                "get",
                "with",
                "without",
                "secure",
                "post-quantum",
                "quantum-safe",
                "lattice-based",
                "code-based",
                "pairing-based",
                "malleable",
                "non-malleable",
                "homomorphic",
                "existing",
                "known",
                "other",
            ];
            let other = |w: &str| !plain.contains(&w);
            if !word.starts_with("encryption") || !last_word(&lower[..start], &[]).is_some_and(other) {
                add(&mut out, id, start, end);
            }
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
    // "Is GGM a PRF?" is about the tree, and not about generic groups.
    if out.iter().any(|s| ["prf", "prg", "puncturable_prf"].contains(&s.id.as_str())) {
        for s in out.iter_mut().filter(|s| s.id == "ggm" && &text[s.start..s.end] == "GGM") {
            if !says_last(&lower[..s.start], &["in", "the"]) {
                (s.id, s.kind) = ("ggm_construction".into(), Kind::Construction);
            }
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
    // "Diffie-Hellman key exchange", "oblivious transfer (OT)"
    out.dedup_by(|b, a| {
        let twice = a.id == b.id && lower.get(a.end..b.start).is_some_and(|gap| ["", "("].contains(&gap.trim()));
        if twice {
            a.end = b.end;
        }
        twice
    });
    let lists = says_first(lower, &["which", "what", "list"]);
    if let Some(i) = out.iter().position(|s| s.id == "rsa" && &lower[s.start..s.end] == "rsa")
        && of_the_scheme(kb, lower, &out, i)
    {
        (out[i].id, out[i].kind) = ("textbook_rsa".into(), Kind::Construction);
    }
    // "Which homomorphic encryption schemes are there?" is after any that
    // are, and not only fully so; so is one after deterministic schemes.
    if lists || out.iter().any(Spot::is_scheme) {
        for s in &mut out {
            let name = &lower[s.start..s.end];
            let of = ["homomorphic encryption", "deterministic encryption"].iter().find(|n| name.starts_with(*n));
            if let Some(of) = of
                && says_first(&lower[s.start + of.len()..], &["scheme", "schemes"])
            {
                (s.id, s.start) = ("pke".into(), s.start + of.len() - "encryption".len());
            }
        }
    }
    // "Statistically hiding" is what the commitments are that hide so.
    for s in out.iter_mut().filter(|s| ["hiding", "binding"].contains(&s.id.as_str())) {
        const FROM_ALL: [&str; 4] = ["statistically", "perfectly", "unconditionally", "information-theoretically"];
        if let Some(word) = last_word(&lower[..s.start], &[]).filter(|w| FROM_ALL.contains(w)) {
            let start = lower[..s.start].rfind(word).unwrap_or(s.start);
            let id = if s.id == "hiding" { "commitment_sh" } else { "commitment_sb" };
            (s.id, s.kind, s.start) = (id.into(), Kind::Primitive, start);
        }
    }

    // "Are SNARKs knowledge sound?" asks of the one whether it has the other,
    // and names no SNARK that is.
    if let [a, b] = &out[..]
        && says_of(lower, a, b)
    {
        return (out, how);
    }
    let notions = out.iter().filter(|s| s.kind == Kind::Notion).count();
    if notions >= 2 && !(lists && out.first().is_some_and(|s| s.kind == Kind::Primitive)) {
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
        // What it never has it is asked for, and not named by.
        let close = close && never(kb, &out[i], &out[i + 1]).is_none();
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

/// Whether a question asks if the first of two things, a primitive, is the
/// second, a notion: "Is FHE IND-CPA secure?", "Are commitments hiding?".
/// Not "Is IND-CPA secure encryption possible?", which names one thing.
fn says_of(lower: &str, a: &Spot, b: &Spot) -> bool {
    const ASKS: [&str; 11] = ["is", "are", "can", "could", "must", "do", "does", "should", "why", "isn't", "aren't"];
    const BEFORE: &str = "is are can could must do does should why isn't aren't a an the all any every each in \
        general it that true known we have";
    (a.kind, b.kind) == (Kind::Primitive, Kind::Notion)
        && says_first(lower, &ASKS)
        && only(&lower[..a.start], BEFORE)
        && only(&lower[a.end..b.start], BETWEEN)
        && only(&lower[b.end..], AFTER)
}

/// What may stand between two names, and after them, in a question that asks
/// whether the one always is the other.
const BETWEEN: &str = "a an the be by been always ever necessarily also really not never even in fact general \
    definition itself automatically must have to scheme schemes system systems construction constructions secure \
    security encryption signature signatures commitment commitments proof proofs satisfy achieve provide guarantee";
const AFTER: &str = "secure security too as well in general by definition always at all scheme schemes encryption";

/// Whether "RSA", the `i`-th of what is named, stands for encryption with it
/// and not for the assumption: "Is RSA CCA secure?", "Is RSA malleable?".
fn of_the_scheme(kb: &KnowledgeBase, lower: &str, spots: &[Spot], i: usize) -> bool {
    const PLAIN: [&str; 18] = [
        "secure", "security", "against", "under", "not", "is", "be", "really", "actually", "ever", "even", "still",
        "provably", "itself", "alone", "achieve", "satisfy", "have",
    ];
    let of_encryption = |s: &Spot| {
        s.kind == Kind::Notion && kb.concept(&s.id).is_some_and(|c| c.tags.iter().any(|t| t == "encryption"))
    };
    let after = &lower[spots[i].end..];
    match spots.get(i + 1) {
        Some(next) if of_encryption(next) => {
            lower[spots[i].end..next.start].split_whitespace().all(|w| PLAIN.contains(&w))
        }
        Some(_) => false,
        None => says_first(lower, &["is", "why", "how"]) && trait_of(after, "").is_some(),
    }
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

/// What a goal says of the constructions that are asked for.
fn condition(kb: &KnowledgeBase, goal: &Term) -> String {
    let of = goal.args().get(1).map(|a| noun(kb, a).0).unwrap_or_default();
    match goal.functor().map_or("", |(n, _)| n) {
        "relies_on" => format!("rely on {of}"),
        "proved_in" => format!("are proven secure in {of}"),
        "depends_on" => format!("are built from {of}"),
        "pq_plausible" => "are plausibly post-quantum".into(),
        "quantum_vulnerable" => "are broken by quantum algorithms".into(),
        "undermined" => "rest on an assumption that fails".into(),
        "grounded" => "rest on an assumption that holds".into(),
        "tagged" => format!("are {}-based", of.replace('_', "-")),
        "setup" => format!("have a {} setup", of.replace('_', "-")),
        "has_notion" | "achieves" => format!("achieve {of}"),
        "lacks" => format!("do not achieve {of}"),
        "malleable" => "are malleable".into(),
        "deterministic" => "are deterministic".into(),
        "is_homomorphic" => "are homomorphic".into(),
        "homomorphic" => format!("are {}", goal.args().get(1).map_or("homomorphic", homomorphic)),
        "broken_by_quantum" => "are broken by quantum algorithms".into(),
        "falsifiable" => "are falsifiable".into(),
        "non_falsifiable" => "are not falsifiable".into(),
        _ => format!("satisfy {}", goal.pretty()),
    }
}

/// What else is asked of the construction that the question begins with, or
/// of several: "is it proven secure in the random oracle model".
fn besides(kb: &KnowledgeBase, goal: &Term, many: bool) -> Option<String> {
    let (does, is) = if many { ("do they", "are they") } else { ("does it", "is it") };
    let of = goal.args().get(1).map(|a| noun(kb, a).0).unwrap_or_default();
    let open = matches!(goal.args().get(1), Some(Term::Var(_)));
    Some(match (goal.functor()?.0, open) {
        ("achieves" | "has_notion", false) => format!("{does} achieve {of}"),
        ("lacks", false) => format!("{is} known not to achieve {of}"),
        ("malleable", _) => format!("{is} malleable"),
        ("deterministic", _) => format!("{is} deterministic"),
        ("is_homomorphic", _) => format!("{is} homomorphic"),
        ("homomorphic", false) => format!("{is} {}", homomorphic(goal.args().get(1)?)),
        ("relies_on", false) => format!("{does} rely on {of}"),
        ("relies_on", true) => format!("which assumptions {does} rely on"),
        ("grounded", _) => format!("{does} rest on an assumption that holds"),
        ("proved_in", false) => format!("{is} proven secure in {of}"),
        ("proved_in", true) => format!("in which models {is} proven secure"),
        _ => return None,
    })
}

/// A query as a question in words, so that a reader can tell whether it is
/// the one that was meant.
pub(crate) fn question_of(kb: &KnowledgeBase, goals: &[Term]) -> String {
    let Some(goal) = goals.first() else { return String::new() };
    let args = goal.args();
    // "Does RSA-OAEP achieve …, and is it proven secure in …?"
    if let (Some(subject @ Term::Sym(_)), [_, more @ ..]) = (args.first(), goals)
        && !more.is_empty()
        && more.iter().all(|g| g.args().first() == Some(subject))
    {
        let many = noun(kb, subject).1;
        let first = question_of(kb, &goals[..1]);
        let first = first.trim_end_matches('?');
        let said: Option<Vec<String>> = more.iter().map(|g| besides(kb, g, many)).collect();
        if let Some(said) = said {
            // What it relies on is asked for what it does.
            let what_for = (goal.functor() == Some(("relies_on", 2)))
                .then(|| {
                    more[0].args().get(1).filter(|_| matches!(more[0].functor(), Some(("achieves" | "has_notion", 2))))
                })
                .flatten();
            let (first, said) = match what_for {
                Some(p) => (format!("{first} to achieve {}", noun(kb, p).0), &said[1..]),
                None => (first.to_string(), &said[..]),
            };
            return format!("{}?", [first].iter().chain(said).cloned().collect::<Vec<_>>().join(", and "));
        }
    }
    let name = goal.functor().map_or("", |(n, _)| n);
    let n = |i: usize| noun(kb, &args[i]).0;
    let open = |i: usize| args.get(i).is_some_and(|a| matches!(a, Term::Var(_)));
    let many = |i: usize| noun(kb, &args[i]).1;
    let does = |i: usize| if many(i) { "do" } else { "does" };
    let is = |i: usize| if many(i) { "are" } else { "is" };
    if let [Term::Var(_), of] = args
        && name == "achieves"
        && goals.len() > 1
    {
        // "Which SNARKs rely on discrete logarithm?"
        let (what, many) = noun(kb, of);
        let what = if many { what } else { format!("constructions of {what}") };
        let (setups, more): (Vec<&Term>, Vec<&Term>) = goals[1..]
            .iter()
            .partition(|g| g.functor() == Some(("setup", 2)) && matches!(g.args().get(1), Some(Term::Var(_))));
        let said: Vec<String> = more.iter().map(|g| condition(kb, g)).collect();
        return match (said.is_empty(), setups.is_empty()) {
            (true, _) => format!("What setup do {what} need?"),
            (_, true) => format!("Which {what} {}?", said.join(" and ")),
            _ => format!("Which {what} {}, and what setup do they need?", said.join(" and ")),
        };
    }
    let is_kind = |g: &&Term| g.functor() == Some(("kind", 2));
    if let ([Term::Var(_), _], "has_notion" | "lacks", true) = (args, name, goals.len() > 1) {
        let of = goals.iter().find(is_kind).map_or("schemes".into(), |g| format!("{}s", kb.display(&g.args()[1])));
        let said: Vec<String> = goals.iter().filter(|g| !is_kind(g)).map(|g| condition(kb, g)).collect();
        return format!("Which {} {}?", of.to_lowercase(), said.join(" and "));
    }
    let encrypts = |g: &Term| g.functor() == Some(("tagged", 2)) && g.args()[1] == Term::sym("encryption");
    let among = goals.get(1).and_then(|g| match g.args() {
        [Term::Var(_), _] if goals.iter().any(encrypts) => Some("Which encryption schemes".to_string()),
        [Term::Var(_), k] if g.functor().is_some_and(|(n, _)| n == "kind") => Some(format!("Which {}s", kb.display(k))),
        _ => None,
    });
    if let (Some(which), [Term::Var(_), ..]) = (&among, args) {
        const SAID: [&str; 9] = [
            "pq_plausible",
            "broken_by_quantum",
            "quantum_vulnerable",
            "undermined",
            "grounded",
            "falsifiable",
            "non_falsifiable",
            "setup",
            "implies",
        ];
        let is_kind = |g: &Term| g.functor().is_some_and(|(n, _)| n == "kind") || encrypts(g);
        if SAID[..7].contains(&name) || TRAITS.iter().any(|t| t.trim_end_matches('(') == name) {
            let said: Vec<String> = goals.iter().filter(|g| !is_kind(g)).map(|g| condition(kb, g)).collect();
            return format!("{which} {}?", said.join(" and "));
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
        ("has_notion", true, false) => format!("What achieves {}?", n(1)),
        ("has_notion", false, true) => format!("Which security notions {} {} achieve?", does(0), n(0)),
        ("has_notion", ..) => format!("{} {} achieve {}?", does(0), n(0), n(1)),
        ("lacks", true, false) => format!("What does not achieve {}?", n(1)),
        ("lacks", false, true) => format!("What {} {} not achieve?", does(0), n(0)),
        ("lacks", ..) if both_primitives(kb, args) => format!("{} {} known never to be {}?", is(0), n(0), n(1)),
        ("lacks", ..) => format!("{} {} known not to achieve {}?", is(0), n(0), n(1)),
        ("malleable" | "deterministic" | "is_homomorphic", ..) => {
            let what = name.trim_start_matches("is_");
            if open(0) { format!("Which schemes are {what}?") } else { format!("{} {} {what}?", is(0), n(0)) }
        }
        ("homomorphic", false, true) => format!("How {} {} homomorphic?", is(0), n(0)),
        ("homomorphic", true, false) => format!("Which schemes are {}?", homomorphic(&args[1])),
        ("homomorphic", false, false) => format!("{} {} {}?", is(0), n(0), homomorphic(&args[1])),
        ("achieves", true, false) => format!("Which constructions of {} are there?", n(1)),
        ("achieves", false, true) => format!("What {} {} achieve?", does(0), n(0)),
        ("achieves", ..) if both_primitives(kb, args) => format!("{} {} also {}?", is(0), n(0), n(1)),
        ("achieves", ..) if is_one_of(kb, &args[1]) => {
            let what = if many(0) { n(1) } else { one_of(kb, &args[1]) };
            format!("{} {} {what}?", is(0), n(0))
        }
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
        ("undermined", ..) => format!("{} {} rest on an assumption that fails?", does(0), n(0)),
        ("grounded", ..) => format!("{} {} rest on an assumption that holds?", does(0), n(0)),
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
                ("Which assumptions give collision resistance?", "implies(Y, crhf), kind(Y, assumption)", ""),
                ("What does witness encryption follow from?", "implies(Y, witness_encryption)", ""),
                ("What can be built in the ROM?", "implies(random_oracle, Y)", ""),
                ("What does a random oracle not give?", "bb_separated(random_oracle, Y)", ""),
                ("Is FHE known from standard assumptions?", "implies(Y, fhe), kind(Y, assumption)", ""),
                ("Is there an encryption scheme from LWE?", "implies(lwe, pke)", ""),
                ("Can encryption schemes be built from one-way functions?", "implies(owf, pke)", ""),
                ("Is there a signature scheme from RSA?", "implies(rsa, signature)", ""),
                ("Is one-way functions the minimal assumption for signatures?", "equivalent(owf, signature)", ""),
                ("Are one-way functions necessary and sufficient for signatures?", "equivalent(owf, signature)", ""),
                ("Is CDH a weaker assumption than DDH?", "implies(ddh, cdh)", ""),
                ("Which of DDH and CDH is stronger?", "implies(ddh, cdh)", ""),
                ("What is the difference between SNARG and SNARK?", "implies(snark, snarg)", ""),
                ("Do signatures assume one-way functions?", "implies(signature, owf)", ""),
                ("Why don't one-way functions give key agreement?", "implies(owf, key_agreement)", ""),
                ("Can't PRGs give key agreement?", "implies(prg, key_agreement)", ""),
                ("Does OWF imply PKE or not?", "implies(owf, pke)", ""),
                ("Does CCA security follow from CPA security?", "notion_implies(ind_cpa, ind_cca2)", ""),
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
        check(
            &kb(),
            &[
                // Each with a sign of its own.
                ("Suppose LWE is hard, and DDH is easy, does PKE exist?", "holds(pke)", "holds(lwe); fails(ddh)"),
                ("Suppose neither LWE nor DDH holds, does PKE exist?", "holds(pke)", "fails(lwe); fails(ddh)"),
                ("If factoring and DDH are easy, does PKE exist?", "holds(pke)", "fails(factoring); fails(ddh)"),
                // What stands and what falls, however it is said.
                ("LWE is not easy", "holds(lwe)", ""),
                ("Isn't LWE hard?", "holds(lwe)", ""),
                ("Is LWE not hard?", "fails(lwe)", ""),
                ("Is it hard to break RSA?", "holds(rsa)", ""),
                ("Is breaking LWE impossible?", "holds(lwe)", ""),
                ("Are there attacks on LWE?", "fails(lwe)", ""),
                ("Can LWE be solved in polynomial time?", "fails(lwe)", ""),
                ("Is factoring in P?", "fails(factoring)", ""),
                ("Is factoring in BQP?", "broken_by_quantum(factoring)", ""),
                ("Does Shor's algorithm break RSA?", "broken_by_quantum(rsa)", ""),
                ("If SAT is in P, do one-way functions exist?", "holds(owf)", "member(sat, p)"),
                // An algorithm for the one is one for the other.
                ("Does factoring being easy break RSA?", "fails(rsa)", "fails(factoring)"),
                ("Does breaking RSA imply factoring?", "fails(factoring)", "fails(rsa)"),
                ("Does solving CDH solve DDH?", "fails(ddh)", "fails(cdh)"),
                ("Does an algorithm for SIS give one for LWE?", "fails(lwe)", "fails(sis)"),
                ("Does breaking LWE mean that public-key encryption does not exist?", "fails(pke)", "fails(lwe)"),
                ("Does the non-existence of OWFs imply P = NP?", "equal(p, np)", "fails(owf)"),
                ("Does P = NP follow from LWE being easy?", "equal(p, np)", "fails(lwe)"),
                ("Does the hardness of factoring rule out P = NP?", "equal(p, np)", "holds(factoring)"),
                ("Does P = NP break one-way functions?", "fails(owf)", "subset(np, p)"),
                ("Can we have signatures without OWFs?", "holds(signature)", "fails(owf)"),
                ("Is there PKE without LWE?", "holds(pke)", "fails(lwe)"),
                ("If one-way functions do not exist, are all signatures broken?", "fails(signature)", "fails(owf)"),
                ("What happens to signatures if one-way functions do not exist?", "holds(signature)", "fails(owf)"),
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
        for (question, supposed) in [
            ("What if LWE were easy?", "fails(lwe)"),
            ("What if LWE turns out to be easy?", "fails(lwe)"),
            ("What if LWE falls?", "fails(lwe)"),
            ("What if LWE isn't hard?", "fails(lwe)"),
            ("What if DDH is false?", "fails(ddh)"),
            ("What if RSA gets broken?", "fails(rsa)"),
            ("What if there is an attack on SIS?", "fails(sis)"),
            ("What if there exists a polynomial-time algorithm for LWE?", "fails(lwe)"),
            ("What would a polynomial-time algorithm for factoring imply?", "fails(factoring)"),
            ("What are the consequences of LWE being easy?", "fails(lwe)"),
            ("What follows from LWE being easy?", "fails(lwe)"),
            ("What does the non-existence of OWFs imply?", "fails(owf)"),
            ("What would it mean for LWE to be easy?", "fails(lwe)"),
            ("What breaks if LWE is easy?", "fails(lwe)"),
            ("What if LWE is not easy?", "holds(lwe)"),
            ("What if LWE cannot be broken?", "holds(lwe)"),
            ("What if there is no efficient algorithm for LWE?", "holds(lwe)"),
            ("What if LWE is easy and SIS, too?", "fails(lwe); fails(sis)"),
            ("What if LWE, SIS and DDH are easy?", "fails(lwe); fails(sis); fails(ddh)"),
            ("What if one-way functions give key agreement?", "implies(owf, key_agreement)"),
            ("Does P = NP kill cryptography?", "subset(np, p)"),
        ] {
            let i = interpret(&kb, question);
            assert_eq!((i.intent, i.hypotheses.join("; ").as_str()), (Intent::WhatIf, supposed), "{question}");
        }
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
                ("Is ML-KEM IND-CCA2 secure?", "has_notion(ml_kem, ind_cca2)", ""),
                ("What is Groth16 based on?", "relies_on(groth16, A)", ""),
                ("What does Schnorr rely on?", "relies_on(schnorr, A)", ""),
                ("Which assumptions does PLONK need?", "relies_on(plonk, A)", ""),
                ("Does PLONK use KZG?", "depends_on(plonk, kzg)", ""),
                ("Is Groth16 secure under q-DLOG?", "grounded(groth16)", "holds(q_dlog)"),
                ("Is Fiat-Shamir secure in the random oracle model?", "proved_in(fiat_shamir, rom)", ""),
                ("In which model is Groth16 proven secure?", "proved_in(groth16, M)", ""),
                ("Is Nova secure?", "relies_on(nova, A), proved_in(nova, M)", ""),
                ("Is Fiat-Shamir secure?", "proved_in(fiat_shamir, M)", ""),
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
                (
                    "Which zkSNARKs are both transparent and post-quantum?",
                    "achieves(C, zk_snark), setup(C, transparent), pq_plausible(C)",
                    "",
                ),
                ("Which SNARKs use pairings?", "achieves(C, snark), tagged(C, pairing)", ""),
                (
                    "Which SNARKs are based on pairings and need a trusted setup?",
                    "achieves(C, snark), tagged(C, pairing), setup(C, S)",
                    "",
                ),
                ("Which encryption schemes are secure under DDH?", "achieves(C, pke), grounded(C)", "holds(ddh)"),
                ("Which signatures are secure under RSA?", "achieves(C, signature), grounded(C)", "holds(rsa)"),
                ("Which signatures are based on RSA?", "achieves(C, signature), relies_on(C, rsa)", ""),
                (
                    "Which signature schemes are secure under RSA in the random oracle model?",
                    "achieves(C, signature), grounded(C), proved_in(C, rom)",
                    "holds(rsa)",
                ),
                ("Which public-key encryption schemes are CCA secure?", "achieves(C, pke_cca)", ""),
                (
                    "Which PKE schemes are IND-CCA2 secure in the standard model?",
                    "achieves(C, pke_cca), proved_in(C, standard_model)",
                    "",
                ),
                ("Which encryption schemes are IND-CPA secure?", "achieves(C, pke)", ""),
                ("Which public-key schemes are post-quantum?", "achieves(C, pke), pq_plausible(C)", ""),
                (
                    "Which of the known constructions are transparent?",
                    "setup(X, transparent), kind(X, construction)",
                    "",
                ),
                ("Which proof systems are transparent?", "setup(X, transparent), kind(X, construction)", ""),
                ("Which constructions rest on factoring?", "implies(factoring, Y)", ""),
                ("Which constructions assume LWE?", "relies_on(C, lwe)", ""),
                ("What if KZG is broken?", "depends_on(C, kzg)", ""),
            ],
        );
    }

    /// What a scheme achieves, under what, and in which model.
    #[test]
    fn one_scheme_and_its_proof() {
        const SECURE: &str = "has_notion(elgamal, ind_cpa), grounded(elgamal)";
        const FROM: &str = "relies_on(elgamal, A), has_notion(elgamal, ind_cpa)";
        let kb = kb();
        check(
            &kb,
            &[
                ("Is ElGamal IND-CPA secure?", "has_notion(elgamal, ind_cpa)", ""),
                ("Is ElGamal IND-CPA secure under CDH?", SECURE, "holds(cdh)"),
                ("Assuming CDH, is ElGamal IND-CPA secure?", SECURE, "holds(cdh)"),
                ("If P ≠ NP, is ElGamal IND-CPA secure?", SECURE, "not_subset(np, p)"),
                ("Is CDH enough for ElGamal to be IND-CPA secure?", SECURE, "holds(cdh)"),
                ("Does DDH imply that ElGamal is IND-CPA secure?", SECURE, "holds(ddh)"),
                (
                    "Does ElGamal give public-key encryption from CDH?",
                    "achieves(elgamal, pke), grounded(elgamal)",
                    "holds(cdh)",
                ),
                ("Is ElGamal secure under CDH?", "grounded(elgamal)", "holds(cdh)"),
                ("If P ≠ NP, is ElGamal secure?", "grounded(elgamal)", "not_subset(np, p)"),
                ("Does CDH suffice for ElGamal?", "grounded(elgamal)", "holds(cdh)"),
                ("Does the security of ElGamal follow from DDH?", "grounded(elgamal)", "holds(ddh)"),
                ("Is ElGamal secure based on the DDH assumption?", "grounded(elgamal)", "holds(ddh)"),
                ("Is Lamport secure under one-way functions?", "grounded(lamport)", "holds(owf)"),
                ("Is KZG binding under q-SDH?", "has_notion(kzg, binding), grounded(kzg)", "holds(q_sdh)"),
                ("Is Lamport's signature secure under OWFs?", "grounded(lamport)", "holds(owf)"),
                (
                    "Is GGM a PRF if one-way functions exist?",
                    "achieves(ggm_construction, prf), grounded(ggm_construction)",
                    "holds(owf)",
                ),
                (
                    "Is Regev encryption secure under lattice assumptions?",
                    "grounded(regev_pke)",
                    "holds(worst_case_lattice)",
                ),
                ("Is Lamport signature secure under OWFs?", "grounded(lamport)", "holds(owf)"),
                (
                    "Assuming DL, are Bulletproofs NIZKs?",
                    "achieves(bulletproofs, nizk_np), grounded(bulletproofs)",
                    "holds(dl)",
                ),
                ("Is Diffie-Hellman secure under DDH?", "holds(key_agreement)", "holds(ddh)"),
                ("If DDH is easy, is Diffie-Hellman key exchange broken?", "fails(key_agreement)", "fails(ddh)"),
                ("What is proven secure under LWE?", "grounded(X), kind(X, construction)", "holds(lwe)"),
                ("Is Lamport secure if one-way functions exist?", "grounded(lamport)", "holds(owf)"),
                // Whether it takes the assumption is another question.
                ("Does ElGamal rely on DDH?", "relies_on(elgamal, ddh)", ""),
                ("Is ElGamal based on DDH?", "relies_on(elgamal, ddh)", ""),
                ("Is DDH necessary for ElGamal?", "relies_on(elgamal, ddh)", ""),
                (
                    "Does the IND-CPA security of ElGamal rely on DDH?",
                    "relies_on(elgamal, ddh), has_notion(elgamal, ind_cpa)",
                    "",
                ),
                // Which one it takes.
                ("Under which assumption is ElGamal IND-CPA secure?", FROM, ""),
                ("What assumption do we need for ElGamal to be IND-CPA secure?", FROM, ""),
                ("Which assumption makes ElGamal IND-CPA secure?", FROM, ""),
                ("What does the IND-CPA security of ElGamal rely on?", FROM, ""),
                ("When is ElGamal IND-CPA secure?", FROM, ""),
                ("Under what assumptions is Schnorr secure?", "relies_on(schnorr, A)", ""),
                ("What is the security of Schnorr based on?", "relies_on(schnorr, A)", ""),
                (
                    "What do we need to assume for Kyber to be CCA secure?",
                    "relies_on(ml_kem, A), has_notion(ml_kem, ind_cca2)",
                    "",
                ),
                // The model of the proof, besides.
                ("Is RSA-OAEP CCA secure in the ROM?", "has_notion(rsa_oaep, ind_cca2), proved_in(rsa_oaep, rom)", ""),
                (
                    "Is RSA-OAEP CCA secure under RSA in the random oracle model?",
                    "has_notion(rsa_oaep, ind_cca2), grounded(rsa_oaep), proved_in(rsa_oaep, rom)",
                    "holds(rsa)",
                ),
                ("Is Schnorr secure in the ROM under DL?", "grounded(schnorr), proved_in(schnorr, rom)", "holds(dl)"),
                (
                    "Is BLS secure under CDH in the ROM?",
                    "grounded(bls_signature), proved_in(bls_signature, rom)",
                    "holds(cdh)",
                ),
                // No assumption is on record for it.
                ("Is STARK secure under LWE?", "relies_on(stark, lwe)", ""),
                ("Is STARK a SNARK under LWE?", "achieves(stark, snark)", ""),
                // Worlds, and what quantum computers break.
                ("In Minicrypt, is ElGamal IND-CPA secure?", SECURE, "holds(owf); fails(key_agreement)"),
                ("If quantum computers exist, is ElGamal IND-CPA secure?", "pq_plausible(elgamal)", ""),
                // Lists.
                ("Which signature schemes are secure under DDH?", "achieves(C, signature), grounded(C)", "holds(ddh)"),
                ("If LWE is hard, which encryption schemes are secure?", "achieves(C, pke), grounded(C)", "holds(lwe)"),
                ("Which constructions are secure if LWE is hard?", "grounded(X), kind(X, construction)", "holds(lwe)"),
            ],
        );
        let read = |q: &str| interpret(&kb, q).reading;
        for (question, said) in [
            (
                "Is ElGamal IND-CPA secure under CDH?",
                "Does ElGamal encryption achieve IND-CPA, and does it rest on an assumption \
                 that holds? Assuming: computational Diffie-Hellman is hard.",
            ),
            (
                "Under which assumption is ElGamal IND-CPA secure?",
                "Which assumptions does ElGamal encryption rely on to achieve IND-CPA?",
            ),
            (
                "Is Schnorr secure?",
                "Which assumptions do Schnorr identification and signatures rely on, and in which models are they \
                 proven secure?",
            ),
            ("Is STARK a SNARK under LWE?", "Is STARK a SNARK? Not taken into account: learning with errors."),
        ] {
            assert_eq!(read(question), said);
        }
    }

    /// What rests on an assumption falls with it, or at least its proof does.
    /// What a scheme has, what it is known to lack, and lists of either.
    #[test]
    fn properties_of_schemes() {
        check(
            &kb(),
            &[
                ("Is ElGamal CCA secure?", "has_notion(elgamal, ind_cca2)", ""),
                ("Why is ElGamal not CCA secure?", "lacks(elgamal, ind_cca2)", ""),
                ("Why is ElGamal not CCA secure under DDH?", "lacks(elgamal, ind_cca2)", ""),
                (
                    "Is ElGamal IND-CPA but not IND-CCA2 secure?",
                    "has_notion(elgamal, ind_cpa), lacks(elgamal, ind_cca2)",
                    "",
                ),
                ("Is ElGamal homomorphic?", "is_homomorphic(elgamal)", ""),
                ("Is Paillier additively homomorphic?", "homomorphic(paillier, additive)", ""),
                ("In what way is Paillier homomorphic?", "homomorphic(paillier, K)", ""),
                (
                    "Is Paillier homomorphic and IND-CPA secure?",
                    "has_notion(paillier, ind_cpa), is_homomorphic(paillier)",
                    "",
                ),
                ("Is ECDSA malleable?", "malleable(ecdsa)", ""),
                ("Is Groth16 non-malleable?", "has_notion(groth16, simulation_extractability)", ""),
                ("Is Kyber non-malleable?", "has_notion(ml_kem, nm_cpa)", ""),
                ("Is Groth16 sound?", "has_notion(groth16, soundness)", ""),
                ("Is Pedersen statistically binding?", "achieves(pedersen, commitment_sb)", ""),
                ("Is Pedersen computationally binding?", "has_notion(pedersen, binding)", ""),
                ("What security does Kyber achieve?", "has_notion(ml_kem, N)", ""),
                ("What does ElGamal not achieve?", "lacks(elgamal, N)", ""),
                ("Is SPHINCS+ secure?", "has_notion(slh_dsa, N)", ""),
                // "RSA" is encryption where it is asked for what encryption has.
                ("Is RSA CCA secure?", "has_notion(textbook_rsa, ind_cca2)", ""),
                ("Is textbook RSA secure?", "has_notion(textbook_rsa, ind_cpa)", ""),
                ("Why is textbook RSA insecure?", "lacks(textbook_rsa, ind_cpa)", ""),
                ("Are RSA signatures existentially unforgeable?", "has_notion(rsa_fdh, euf_cma)", ""),
                ("Is RSA PKCS#1 v1.5 CCA secure?", "has_notion(rsa_pkcs1, ind_cca2)", ""),
                // A symmetric scheme is no public-key encryption.
                ("Is GCM a CCA-secure encryption scheme?", "has_notion(gcm, ind_cca2)", ""),
                ("Is CTR CPA secure?", "has_notion(ctr_mode, ind_cpa)", ""),
                // Lists.
                (
                    "Which encryption schemes are homomorphic?",
                    "is_homomorphic(C), kind(C, construction), tagged(C, encryption)",
                    "",
                ),
                ("Which SNARKs are not malleable?", "achieves(C, snark), has_notion(C, simulation_extractability)", ""),
                ("Which signature schemes are deterministic?", "achieves(C, signature), deterministic(C)", ""),
                ("Which signatures are strongly unforgeable?", "achieves(C, signature), has_notion(C, suf_cma)", ""),
                ("Which commitments are both hiding and binding?", "achieves(C, commitment)", ""),
                (
                    "Which commitments are statistically hiding?",
                    "achieves(C, commitment), achieves(C, commitment_sh)",
                    "",
                ),
                (
                    "Which schemes are IND-CPA secure but not IND-CCA2 secure?",
                    "has_notion(C, ind_cpa), lacks(C, ind_cca2), kind(C, construction)",
                    "",
                ),
            ],
        );
    }

    /// Of a primitive it is asked what all of its instances have.
    #[test]
    fn properties_of_primitives() {
        check(
            &kb(),
            &[
                ("Are SNARKs knowledge sound?", "has_notion(snark, knowledge_soundness)", ""),
                ("Is FHE IND-CPA secure?", "has_notion(fhe, ind_cpa)", ""),
                ("Is authenticated encryption CCA secure?", "has_notion(ae, ind_cca2)", ""),
                ("Can FHE be CCA secure?", "has_notion(fhe, ind_cca2)", ""),
                ("Can CCA-secure encryption be homomorphic?", "has_notion(fhe, ind_cca2)", ""),
                ("Why can CCA-secure encryption not be homomorphic?", "lacks(fhe, ind_cca2)", ""),
                ("Can a CPA-secure scheme be deterministic?", "has_notion(det_pke, ind_cpa)", ""),
                ("Can CCA-secure encryption be malleable?", "notion_separated(ind_cca2, nm_cpa)", ""),
                ("Is every CCA-secure scheme non-malleable?", "notion_implies(ind_cca2, nm_cpa)", ""),
                // Some are, and others need not be.
                ("Is PKE CCA secure?", "notion_implies(ind_cpa, ind_cca2)", ""),
                ("Can PKE be CCA secure?", "achieves(C, pke), has_notion(C, ind_cca2)", ""),
                ("Are signatures strongly unforgeable?", "notion_implies(euf_cma, suf_cma)", ""),
                ("Is every SNARK zero-knowledge?", "notion_implies(knowledge_soundness, zero_knowledge)", ""),
                ("Can a SNARK be zero-knowledge?", "achieves(C, snark), has_notion(C, zero_knowledge)", ""),
                (
                    "Can a commitment be both statistically hiding and statistically binding?",
                    "achieves(commitment_sh, commitment_sb)",
                    "",
                ),
            ],
        );
    }

    /// What is not on record is not answered by something else that is.
    #[test]
    fn conditions_that_are_not_on_record() {
        let kb = kb();
        for q in [
            "Which SNARKs have a linear-time prover?",
            "Which signature schemes are aggregatable?",
            "Which SNARKs are recursive?",
            "Which signatures are homomorphic?",
            "Which SNARKs are zero-knowledge or simulation-extractable?",
            "Is Groth16 perfectly zero-knowledge?",
            "Is RSA with random padding CCA secure?",
            "Is RSA-PSS secure?",
            "Is CBC-MAC secure?",
            "Does DDH give ring signatures?",
            "Does DDH give oblivious PRFs?",
            "Are threshold signatures possible from LWE?",
        ] {
            let i = interpret(&kb, q);
            assert_eq!((i.intent.clone(), i.query.clone()), (Intent::Unknown, None), "{q}\n{}", i.reading);
        }
    }

    #[test]
    fn what_falls_with_an_assumption() {
        let kb = kb();
        check(
            &kb,
            &[
                ("Does breaking LWE break Kyber?", "undermined(ml_kem)", "fails(lwe)"),
                ("Would an attack on DDH break ElGamal?", "undermined(elgamal)", "fails(ddh)"),
                ("If LWE is easy, is Kyber broken?", "undermined(ml_kem)", "fails(lwe)"),
                ("Is Kyber still secure if LWE is easy?", "grounded(ml_kem)", "fails(lwe)"),
                (
                    "If DDH is easy, is ElGamal still IND-CPA secure?",
                    "has_notion(elgamal, ind_cpa), grounded(elgamal)",
                    "fails(ddh)",
                ),
                ("What happens to Kyber if LWE is easy?", "undermined(ml_kem)", "fails(lwe)"),
                ("Does P = NP break ElGamal?", "undermined(elgamal)", "subset(np, p)"),
                (
                    "Which SNARKs break if discrete logarithms are easy?",
                    "achieves(C, snark), undermined(C)",
                    "fails(dl)",
                ),
                (
                    "Which constructions break if factoring is easy?",
                    "undermined(X), kind(X, construction)",
                    "fails(factoring)",
                ),
                (
                    "If quantum computers exist and LWE is easy, is Kyber broken?",
                    "undermined(ml_kem)",
                    "quantum_adversary; fails(lwe)",
                ),
                // Of quantum computers alone it is known what they break.
                ("Do quantum computers break Groth16?", "quantum_vulnerable(groth16)", ""),
                ("If quantum computers exist, is Groth16 broken?", "quantum_vulnerable(groth16)", ""),
                ("If quantum computers exist, is Groth16 secure?", "pq_plausible(groth16)", ""),
                ("Is a STARK sound if quantum computers exist?", "pq_plausible(stark)", ""),
                ("If quantum computers exist, is factoring easy?", "broken_by_quantum(factoring)", ""),
                ("If quantum computers exist, does PKE exist?", "achieves(C, pke), pq_plausible(C)", ""),
                ("If quantum computers exist, do one-way functions exist?", "holds(owf)", "quantum_adversary"),
                (
                    "Which signature schemes break if quantum computers exist?",
                    "achieves(C, signature), quantum_vulnerable(C)",
                    "",
                ),
                (
                    "Which signature schemes survive if quantum computers exist?",
                    "achieves(C, signature), pq_plausible(C)",
                    "",
                ),
                (
                    "If quantum computers exist, which assumptions fail?",
                    "broken_by_quantum(X), kind(X, assumption)",
                    "",
                ),
            ],
        );
        // Those that survive are told apart in the list of what does not.
        for q in [
            "What breaks if LWE is easy?",
            "Which SNARKs survive if discrete logarithms are easy?",
            "If P = NP, is cryptography possible?",
            "Does anything break if LWE is easy?",
        ] {
            assert_eq!(interpret(&kb, q).intent, Intent::WhatIf, "{q}");
        }
        assert_eq!(
            interpret(&kb, "Does breaking LWE break Kyber?").reading,
            "Does ML-KEM (Kyber) rest on an assumption that fails? Assuming: learning with errors is easy."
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
                ("Does Naor's commitment need pseudorandom generators?", "depends_on(naor_commitment, prg)", ""),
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
                // The weakest one is necessary, too, if there is such a one.
                ("What is the weakest assumption for signatures?", "equivalent(signature, Y)", ""),
                (
                    "What is the weakest assumption for public-key encryption?",
                    "implies(Y, pke), kind(Y, assumption)",
                    "",
                ),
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
            "What is known about time-lock puzzles?",
            "What if the sky falls?",
            "What if one-way functions do not give public-key encryption?",
            "Which SNARKs are not pairing-based?",
            "Which SNARKs avoid pairings?",
            "Are there SNARKs without pairings?",
            "Is there a NIZK without a CRS?",
            "Which searchable encryption schemes are secure under DDH?",
            "Which elliptic-curve assumptions are broken by quantum computers?",
            "If DDH is easy, is Threema broken?",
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
            "undermined(ml_kem)",
            "undermined(X), kind(X, construction)",
            "achieves(X, snark), undermined(X)",
            "grounded(schnorr)",
            "grounded(X), kind(X, construction)",
            "achieves(X, signature), grounded(X)",
            "achieves(rsa_oaep, pke_cca), proved_in(rsa_oaep, rom)",
            "achieves(schnorr, signature), grounded(schnorr), proved_in(schnorr, rom)",
            "grounded(schnorr), proved_in(schnorr, rom)",
            "relies_on(elgamal, X), achieves(elgamal, pke)",
            "relies_on(elgamal, ddh), achieves(elgamal, pke)",
            "relies_on(rsa_oaep, X), achieves(rsa_oaep, pke_cca), proved_in(rsa_oaep, rom)",
            "relies_on(schnorr, X), proved_in(schnorr, M)",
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

    /// The same with what is assumed, as it stands under an answer.
    #[test]
    fn its_own_assumptions_are_read_back() {
        let kb = kb();
        for (query, hypotheses) in [
            ("holds(pke)", vec!["holds(lwe)"]),
            ("holds(pke)", vec!["fails(lwe)", "holds(ddh)"]),
            ("holds(owf)", vec!["subset(np, p)"]),
            ("holds(owf)", vec!["not_subset(np, bpp)", "quantum_adversary"]),
            ("holds(owf)", vec!["member(sat, p)"]),
            ("holds(key_agreement)", vec!["implies(owf, key_agreement)", "holds(owf)"]),
            ("grounded(schnorr)", vec!["holds(ddh)"]),
            ("achieves(elgamal, pke), grounded(elgamal)", vec!["holds(cdh)"]),
            ("grounded(ml_kem)", vec!["fails(lwe)"]),
            ("undermined(ml_kem)", vec!["fails(lwe)"]),
        ] {
            let hypotheses: Vec<String> = hypotheses.iter().map(|h| h.to_string()).collect();
            let words = describe(&kb, &Intent::Whether, Some(query), &hypotheses);
            let read = interpret(&kb, &words);
            assert_eq!((read.query.as_deref(), read.hypotheses), (Some(query), hypotheses), "{words}");
        }
        let read = interpret(&kb, "Assuming: LWE is hard, does PKE exist?");
        assert_eq!((read.query.as_deref(), read.hypotheses.join("; ").as_str()), (Some("holds(pke)"), "holds(lwe)"));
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
