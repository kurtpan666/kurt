//! What the commands show: answers, concepts, papers and their statements.
//! It is written on a [`Page`], which the terminal prints and `kurt mcp`
//! hands to the agent that asked.

use std::fmt::Write as _;
use std::path::Path;

use anyhow::{Context, bail};
use kurt_kb::nl::Intent;
use kurt_kb::verdict::{self, Decision, Named};
use kurt_kb::{KnowledgeBase, Resolution, reason};

/// Text for a person at a terminal, or for an agent.
#[derive(Debug, Default)]
pub struct Page(String);

impl Page {
    pub fn line(&mut self, args: std::fmt::Arguments<'_>) {
        // Writing to a string does not fail.
        let _ = self.0.write_fmt(args);
        self.0.push('\n');
    }

    pub fn into_text(self) -> String {
        self.0
    }

    pub fn print(&self) {
        print!("{}", self.0);
    }
}

/// One line on a page, as `println!` prints one.
macro_rules! say {
    ($page:expr) => {
        $page.line(format_args!(""))
    };
    ($page:expr, $($arg:tt)+) => {
        $page.line(format_args!($($arg)+))
    };
}
pub(crate) use say;

/// A question, as `kurt ask` takes it.
#[derive(Debug, Default)]
pub struct Question<'a> {
    pub text: &'a str,
    /// Hypotheses in words or as atoms: "P = NP", `holds(io)`.
    pub assume: &'a [String],
    pub limit: usize,
    /// Say what each answer rests on.
    pub evidence: bool,
    pub json: bool,
}

/// The answer to a question: how it was read, then yes, no or not known,
/// with the derivations the kernel checked. Questions the knowledge base
/// cannot read are put to the library of papers kept at `library_at`.
pub fn answer(o: &mut Page, kb: &KnowledgeBase, library_at: &Path, q: &Question) -> anyhow::Result<()> {
    let interp = kurt_kb::nl::interpret(kb, q.text);
    let mut hyps: Vec<String> = assumptions(kb, q.assume)?.iter().map(|h| h.pretty()).collect();
    hyps.extend(interp.hypotheses.iter().cloned());
    if let (Intent::Explain { of }, false) = (&interp.intent, q.json) {
        say!(o, "Read as: {}", interp.reading);
        return describe(o, kb, of);
    }
    let Some(query) = interp.query.clone() else {
        if !matches!(interp.intent, Intent::Worlds | Intent::WhatIf) {
            if !q.json && papers_for(o, kb, library_at, q.text) {
                return Ok(());
            }
            bail!("could not read the question; name what it is about, or write a query such as `implies(owf, X)`");
        }
        let found = verdict::scenario(kb, &kb.model_with(&reason::parse_hypotheses(&hyps)?)?);
        if q.json {
            let answer = serde_json::json!({ "interpretation": interp, "scenario": found });
            say!(o, "{}", serde_json::to_string_pretty(&answer)?);
        } else {
            say!(o, "Read as: {}", interp.reading);
            scenario(o, &found, interp.intent == Intent::Worlds);
        }
        return Ok(());
    };
    let r = reason::ask(kb, &query, &hyps, q.limit)?;
    if q.json {
        say!(o, "{}", serde_json::to_string_pretty(&serde_json::json!({ "interpretation": interp, "response": r }))?);
        return Ok(());
    }
    say!(o, "Read as: {}", interp.reading);
    say!(o, "Query:   {query}");
    if !hyps.is_empty() {
        say!(o, "Assuming: {}", hyps.join(", "));
    }
    for c in &r.contradictions {
        say!(o, "\nThe hypotheses are inconsistent with the knowledge base:");
        proof(o, c, "  ");
    }
    say!(o);
    if let (Some(decision), Some(it), true) = (r.decision, &r.around, r.answers.is_empty()) {
        return around(o, kb, decision, it, &hyps, q.evidence);
    }
    if r.answers.is_empty() {
        say!(o, "Nothing known.");
    }
    for (i, a) in r.answers.iter().enumerate() {
        let b: Vec<String> = a.bindings.iter().map(|(v, b)| format!("{v} = {}", b.label)).collect();
        if b.is_empty() {
            say!(o, "Yes.");
        } else {
            say!(o, "{}. {}", i + 1, b.join(", "));
        }
        for p in &a.proofs {
            proof(o, p, "   ");
            if q.evidence {
                rests_on(o, kb, &p.goal, &hyps, "     ")?;
            }
        }
    }
    if r.truncated {
        say!(o, "(more answers exist; raise the limit)");
    }
    // What a construction rests on that is secure.
    sides(o, r.around.iter().flat_map(|a| &a.sides));
    Ok(())
}

/// The concept that `typed` names, as [`concept`] shows it; or the concepts
/// it may name; or what became of a retired one. An error if there is none,
/// saying why.
pub fn find_concept(o: &mut Page, kb: &KnowledgeBase, typed: &str) -> anyhow::Result<()> {
    let found = kb.resolve(typed);
    match &found {
        Resolution::Found { concept: c, by } => {
            if let Some(note) = by.note(c) {
                say!(o, "{note}\n");
            }
            concept(o, kb, &c.id)
        }
        Resolution::Several(cs) => {
            say!(o, "Several concepts fit `{}`; ask again with one of these:", typed.trim());
            for c in cs.iter().take(12) {
                let uid = c.uid.as_deref().map(|u| format!("{u} ")).unwrap_or_default();
                say!(o, "  {uid}{} ({}, {}): {}", c.id, c.name, c.kind.as_str(), c.summary);
            }
            Ok(())
        }
        Resolution::Retired { entry, successors } => {
            say!(o, "{}", kurt_kb::resolve::retired_sentence(entry, successors));
            Ok(())
        }
        other => bail!("{}", other.failure(typed).unwrap_or_default()),
    }
}

/// All that the knowledge base says of a concept, in groups that read like
/// answers, the works it cites, and where it is found in other systems.
pub fn concept(o: &mut Page, kb: &KnowledgeBase, id: &str) -> anyhow::Result<()> {
    let card = kurt_kb::card::card(kb, id).with_context(|| format!("no concept `{id}`"))?;
    say!(o, "{} ({})", card.concept.name, card.concept.kind.as_str());
    match (&card.concept.uid, &card.uri) {
        (Some(uid), Some(uri)) => say!(o, "ID {uid} · {uri} · symbol {}", card.concept.id),
        _ => say!(o, "symbol {}", card.concept.id),
    }
    say!(o, "{}", card.concept.summary);
    let mut cited: Vec<String> = card.references.iter().map(|r| r.key.clone()).collect();
    let mut cite = |keys: &[String]| {
        for k in keys {
            if !cited.contains(k) {
                cited.push(k.clone());
            }
        }
    };
    for t in &card.traits {
        cite(&t.cite);
    }
    for a in &card.aspects {
        a.lines.iter().for_each(|l| cite(&l.cite));
        a.items.iter().for_each(|i| cite(&i.cite));
    }
    if !card.traits.is_empty() {
        say!(o, "It is: {}", card.traits.iter().map(|t| t.text.as_str()).collect::<Vec<_>>().join(", "));
    }
    let with = |text: &str, cite: &[String]| match cite {
        [] => text.to_string(),
        _ => format!("{text} [{}]", cite.join(", ")),
    };
    for a in &card.aspects {
        say!(o, "\n{}", a.heading);
        for l in &a.lines {
            say!(o, "  {}", with(&l.text, &l.cite));
        }
        if !a.items.is_empty() {
            let items: Vec<String> = a.items.iter().map(|i| with(&i.name, &i.cite)).collect();
            say!(o, "  {}", items.join("; "));
        }
        if let Some(q) = &a.question {
            say!(o, "  and {} more: kurt ask \"{q}\"", a.more);
        }
    }
    if !card.elsewhere.is_empty() {
        say!(o, "\nElsewhere");
    }
    let places = |ps: &[kurt_kb::card::Place]| {
        ps.iter().map(|p| format!("{} <{}>", p.system.label(&p.id), p.url)).collect::<Vec<_>>().join(", ")
    };
    if !card.elsewhere.same.is_empty() {
        say!(o, "  The same: {}", places(&card.elsewhere.same));
    }
    for n in &card.elsewhere.near {
        say!(o, "  Near: {}. {}", places(&n.places), n.note);
    }
    let works: Vec<_> = cited.iter().filter_map(|k| kb.reference(k)).collect();
    if !works.is_empty() {
        say!(o, "\nReferences");
    }
    for r in works {
        say!(o, "  [{}] {}", r.key, r.citation());
    }
    Ok(())
}

/// The ID of every concept, with its symbol, name and entries in other
/// systems, then the retired IDs; or all that as JSON.
pub fn ids(o: &mut Page, kb: &KnowledgeBase, json: bool) -> anyhow::Result<()> {
    let mut concepts: Vec<_> = kb.concepts().iter().collect();
    concepts.sort_by(|a, b| a.uid.cmp(&b.uid).then(a.id.cmp(&b.id)));
    if json {
        let list: Vec<serde_json::Value> = concepts
            .iter()
            .map(|c| {
                serde_json::json!({
                    "uid": c.uid,
                    "uri": c.uri(),
                    "id": c.id,
                    "name": c.name,
                    "kind": c.kind,
                    "was": c.was,
                    "same_as": c.same_as,
                    "close_to": c.close_to,
                })
            })
            .collect();
        let all = serde_json::json!({ "concepts": list, "retired": kb.register().retired });
        say!(o, "{}", serde_json::to_string_pretty(&all)?);
        return Ok(());
    }
    for c in &concepts {
        let elsewhere: Vec<String> = c.same_as.iter().map(|(s, id)| format!("{} {id}", s.as_str())).collect();
        let elsewhere = if elsewhere.is_empty() { String::new() } else { format!("  [{}]", elsewhere.join(", ")) };
        say!(o, "{:6}  {:24}  {}{elsewhere}", c.uid.as_deref().unwrap_or("-"), c.id, c.name);
    }
    for r in &kb.register().retired {
        say!(o, "{:6}  {:24}  {} (retired on {})", r.id, r.symbol, r.name, r.date);
    }
    Ok(())
}

/// A paper on this computer, read: a PDF, or the LaTeX source with the files
/// it includes. Whether it was the source.
pub fn read_paper(kb: &KnowledgeBase, paper: &Path) -> anyhow::Result<(kurt_paper::PaperAnalysis, bool)> {
    let is_tex = paper.extension().is_some_and(|e| e.eq_ignore_ascii_case("tex"));
    let a = if is_tex {
        // Included files are looked up next to the document.
        let dir = paper.parent().map(Path::to_path_buf).unwrap_or_default();
        let name = paper.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let load = |p: &str| kurt_tex::encoding::read(&dir.join(p)).ok();
        let text = load(&name).with_context(|| format!("reading {}", paper.display()))?;
        let doc = kurt_tex::parse(&name, &text, &load);
        for d in &doc.diagnostics {
            eprintln!("{}:{}: {}", doc.files[d.loc.file as usize], d.loc.line, d.message);
        }
        kurt_paper::analyze_tex(kb, &doc, &kurt_paper::paper_id(text.as_bytes()))
    } else {
        let bytes = std::fs::read(paper).with_context(|| format!("reading {}", paper.display()))?;
        let text = kurt_paper::extract(&bytes)?;
        kurt_paper::analyze(kb, &text, &kurt_paper::paper_id(&bytes))
    };
    Ok((a, is_tex))
}

fn status(s: kurt_paper::CheckStatus) -> &'static str {
    match s {
        kurt_paper::CheckStatus::Known => "known",
        kurt_paper::CheckStatus::Separated => "ruled out",
        kurt_paper::CheckStatus::Open => "open",
    }
}

/// What `kurt analyze` finds in a paper. `closer` says how to read one
/// statement closely.
pub fn analysis(o: &mut Page, a: &kurt_paper::PaperAnalysis, is_tex: bool, closer: &str) {
    say!(o, "{}\n{}", a.title, a.authors.join(", "));
    if is_tex {
        say!(o, "{} words, read from the LaTeX source", a.words);
    } else {
        say!(o, "{} pages, {} words, text by {}", a.pages, a.words, a.extraction);
    }
    say!(o, "\nStructure: {} sections, {} numbered statements", a.sections.len(), a.elements.len());
    for e in &a.elements {
        let place = match &e.element.anchor {
            Some(at) => format!("line {}", at.line),
            None => format!("p. {}", e.element.page),
        };
        let bare = e.element.kind.is_provable() && e.element.proof.is_none();
        say!(o, "  {} ({place}){}", e.heading, if bare { "  [no proof found]" } else { "" });
    }
    say!(o, "\nConcepts:");
    for c in a.concepts.iter().take(25) {
        say!(o, "  {} ({}) x{}", c.name, c.kind.as_str(), c.count);
    }
    if a.claims.iter().any(|c| !c.checks.is_empty()) {
        say!(o, "\nClaims checked against the knowledge base:");
        for c in a.claims.iter().filter(|c| !c.checks.is_empty()) {
            say!(o, "  {}, read as: {}", heading_of(a, &c.claim.element), read_as(&c.reading));
            for k in &c.checks {
                say!(o, "    [{}] {}", status(k.status), k.note);
            }
        }
    }
    if !a.game_sketches.is_empty() {
        say!(o, "\nSequences of games:");
        for g in &a.game_sketches {
            let verdict = match &g.check {
                Some(c) => match c.claim_holds {
                    Some(true) => format!("the hops add up to {}, which the claimed bound covers", c.derived),
                    Some(false) => format!("the hops add up to {}, which the claimed bound does NOT cover", c.derived),
                    None => format!("the hops add up to {}", c.derived),
                },
                None => "not every hop could be read".to_string(),
            };
            say!(o, "  {}: {} ({} of {} hops read); {verdict}", g.element, g.games.join(" -> "), g.hops_read, g.hops);
        }
    }
    if !a.reading.notes.is_empty() {
        say!(o, "\nFor a careful reader (more {closer}):");
        for n in &a.reading.notes {
            say!(o, "  {}: {}", heading_of(a, &n.element), n.text);
        }
    }
    if !a.advice.is_empty() {
        say!(o, "\nAdvice:");
        for x in &a.advice {
            say!(o, "  [{:?}] {}: {}", x.severity, x.title, x.text);
        }
    }
    for w in &a.warnings {
        say!(o, "warning: {w}");
    }
}

pub fn proof(o: &mut Page, p: &reason::Proof, indent: &str) {
    let status = if p.verified {
        let digest = p.kernel.as_ref().map(|k| k.digest.clone()).unwrap_or_default();
        format!("kernel-checked, certificate {}", &digest[..digest.len().min(16)])
    } else {
        format!("NOT VERIFIED: {}", p.error.clone().unwrap_or_default())
    };
    say!(o, "{indent}{} [{status}{}]", p.pretty, if p.conditional { ", conditional on the hypotheses" } else { "" });
    for line in p.text.lines() {
        say!(o, "{indent}  {line}");
    }
    if !p.citations.is_empty() {
        say!(o, "{indent}  sources: {}", p.citations.join(", "));
    }
    // The fine print of a fact, which its bare atom loses: "running time
    // analysed on paper only". Rules are named in the derivation already.
    for (i, step) in p.steps.iter().enumerate().filter(|(_, s)| s.by == "axiom") {
        if let Some(note) = &step.note {
            say!(o, "{indent}  note on step {i}: {note}");
        }
    }
}

/// The hypotheses given with `--assume`, in words or as atoms.
pub fn assumptions(kb: &KnowledgeBase, given: &[String]) -> anyhow::Result<Vec<kurt_kernel::Term>> {
    let mut out = Vec::new();
    for text in given {
        let read = kurt_kb::nl::read_assumptions(kb, text).map_err(|part| {
            anyhow::anyhow!("could not read the assumption `{part}`; try \"P = NP\", \"LWE is easy\" or `holds(io)`")
        })?;
        out.extend(read);
    }
    Ok(out)
}

/// What the knowledge base says about a concept, in short.
pub fn describe(o: &mut Page, kb: &KnowledgeBase, id: &str) -> anyhow::Result<()> {
    let card = kurt_kb::card::card(kb, id).with_context(|| format!("no concept `{id}`"))?;
    say!(o, "\n{}\n{}", card.concept.name, card.concept.summary);
    if !card.references.is_empty() {
        say!(o);
    }
    for r in &card.references {
        say!(o, "[{}] {}", r.key, r.citation());
    }
    say!(o, "\nMore: kurt kb concept {id}");
    Ok(())
}

/// The library of papers kept at `path`, or as much of it as can be read.
pub fn library(path: &Path, kb: &KnowledgeBase) -> kurt_corpus::Corpus {
    let (c, trouble) = kurt_corpus::Corpus::recover(path, kb);
    if let Some(e) = trouble {
        eprintln!("{e}\nThe papers of SNARK Express come back with: kurt corpus sync");
    }
    c
}

/// Papers of the library on a question that the knowledge base cannot read.
/// Whether there are any.
pub fn papers_for(o: &mut Page, kb: &KnowledgeBase, library_at: &Path, question: &str) -> bool {
    let c = library(library_at, kb);
    let q = kurt_corpus::SearchQuery { q: question.into(), question: true, limit: Some(5), ..Default::default() };
    let hits = c.search(Some(kb), &q).hits;
    if !hits.is_empty() {
        say!(o, "This is no question for the knowledge base. Papers that may help:\n");
    }
    for h in &hits {
        paper(o, &h.paper);
    }
    !hits.is_empty()
}

pub fn named(items: &[Named]) -> String {
    let one =
        |n: &Named| if n.cite.is_empty() { n.name.clone() } else { format!("{} [{}]", n.name, n.cite.join(", ")) };
    items.iter().map(one).collect::<Vec<_>>().join("; ")
}

pub fn sides<'a>(o: &mut Page, sides: impl IntoIterator<Item = &'a verdict::Side>) {
    for s in sides {
        let more = if s.more > 0 { format!("; and {} more", s.more) } else { String::new() };
        say!(o, "\n{}: {}{more}", s.heading, named(&s.items));
    }
}

/// No, or not known: what speaks against it, what is known around it, and
/// what would settle it.
pub fn around(
    o: &mut Page,
    kb: &KnowledgeBase,
    decision: Decision,
    around: &verdict::Around,
    hyps: &[String],
    evidence: bool,
) -> anyhow::Result<()> {
    say!(
        o,
        "{}",
        match decision {
            Decision::Yes => "Yes.",
            Decision::No if around.against.iter().all(|p| p.steps.len() == 1 && p.conditional) => {
                "No: the hypotheses say otherwise."
            }
            Decision::No => "No: the opposite is derived.",
            Decision::NoBlackBox => "Not by a black-box construction. Other techniques are not ruled out.",
            Decision::Open => "Not known: neither this nor its opposite can be derived.",
            Decision::Unrecorded => "Not stated in the knowledge base.",
        }
    );
    for p in &around.against {
        proof(o, p, "   ");
        if evidence {
            rests_on(o, kb, &p.goal, hyps, "     ")?;
        }
    }
    for t in &around.together {
        say!(o, "\nTogether with {}: {} [{}]", named(&t.with), t.text, t.cite.join(", "));
    }
    sides(o, &around.sides);
    for q in &around.open {
        say!(o, "\nOpen question: {}. {}", q.name, q.summary);
        if !q.barriers.is_empty() {
            say!(o, "  in the way: {}", named(&q.barriers));
        }
    }
    let settles = verdict::settles(kb, &around.goal, &reason::parse_hypotheses(hyps)?)?;
    if !settles.is_empty() {
        say!(o, "\nWhat would settle it:");
        for s in settles {
            let word = if s.decision == Decision::Yes { "yes" } else { "no" };
            say!(o, "  {word}, if {} [{}]", s.text, s.cite.join(", "));
        }
    }
    Ok(())
}

pub fn scenario(o: &mut Page, s: &verdict::Scenario, about_worlds: bool) {
    for c in &s.contradictions {
        say!(o, "\nThe hypotheses are inconsistent with the knowledge base:");
        proof(o, c, "  ");
    }
    fn list(o: &mut Page, heading: &str, items: &[Named]) {
        if !items.is_empty() {
            say!(o, "\n{heading}: {}", named(items));
        }
    }
    let decided = s.worlds.iter().any(|w| w.excluded.is_some() || w.at_least.is_some());
    if !about_worlds {
        let lists = [&s.apart, &s.stand, &s.secure, &s.fall, &s.lose];
        let nothing = lists.iter().all(|l| l.is_empty()) && s.equal.is_empty();
        if nothing && !decided {
            say!(o, "\nNothing that Kurt can derive.");
        }
        for set in &s.equal {
            say!(
                o,
                "\nOne and the same class: {}",
                set.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join(" = ")
            );
        }
        list(o, "Different classes", &s.apart);
        list(o, "These exist or hold", &s.stand);
        list(o, "These are proven secure", &s.secure);
        list(o, "These do not exist or hold", &s.fall);
        list(o, "These lose their proof of security", &s.lose);
    }
    if about_worlds || decided {
        say!(o);
        for w in &s.worlds {
            let (standing, why) = match (&w.excluded, &w.at_least) {
                (Some(p), _) => ("excluded", format!(" [{}]", p.citations.join(", "))),
                (None, Some(_)) => ("at least this", String::new()),
                (None, None) => ("possible", String::new()),
            };
            say!(o, "{:13} {standing}{}", w.name, if why == " []" { "" } else { &why });
        }
    }
}

/// What an answer hangs on: each result and hypothesis, asked for again
/// without it.
pub fn rests_on(
    o: &mut Page,
    kb: &KnowledgeBase,
    goal: &kurt_kernel::Term,
    hyps: &[String],
    indent: &str,
) -> anyhow::Result<()> {
    let Some(e) = kurt_kb::evidence::evidence(kb, goal, &reason::parse_hypotheses(hyps)?)? else { return Ok(()) };
    say!(o, "{indent}Rests on:");
    for r in &e.results {
        let role = if r.essential {
            "the answer hangs on it".to_string()
        } else {
            format!("can do without it, by [{}]", r.instead.join("], ["))
        };
        say!(o, "{indent}  [{}] for {}; {role}", r.key, r.used_for.join("; "));
    }
    for h in &e.hypotheses {
        say!(o, "{indent}  assumed: {}; {}", h.text, if h.needed { "needed" } else { "not needed" });
    }
    for u in &e.unproven {
        say!(o, "{indent}  not a theorem ({:?}): {}", u.status, u.text);
    }
    Ok(())
}

/// The pieces of a claim on one line: "DDH ⇒ ElGamal encryption: IND-CPA".
pub fn read_as(pieces: &[kurt_paper::Piece]) -> String {
    let mut out = String::new();
    for p in pieces {
        if !out.is_empty() && !matches!(p.text.as_str(), "," | ":") {
            out.push(' ');
        }
        out.push_str(&if p.tag { format!("[{}]", p.text) } else { p.text.clone() });
    }
    out
}

pub fn heading_of(a: &kurt_paper::PaperAnalysis, id: &str) -> String {
    a.elements.iter().find(|e| e.element.id == id).map_or_else(|| id.to_string(), |e| e.heading.clone())
}

/// One statement, named as the paper numbers it ("Theorem 3.2") or by its
/// whole heading: what it rests on, and its proof sentence by sentence.
pub fn statement(o: &mut Page, a: &kurt_paper::PaperAnalysis, name: &str, json: bool) -> anyhow::Result<()> {
    let wanted = name.trim().to_lowercase();
    let id = wanted.replace(' ', "-");
    let read: Vec<&kurt_paper::ElementReport> =
        a.elements.iter().filter(|e| a.reading.statements.contains_key(&e.element.id)).collect();
    let headed = |e: &kurt_paper::ElementReport| {
        let h = e.heading.to_lowercase();
        h == wanted || h.starts_with(&format!("{wanted} ("))
    };
    let found = read.iter().find(|e| e.element.id == id).or_else(|| read.iter().find(|e| headed(e)));
    let Some((e, x)) = found.and_then(|e| Some((*e, a.reading.statements.get(&e.element.id)?))) else {
        let known: Vec<&str> = read.iter().map(|e| e.heading.split(" (").next().unwrap_or(&e.heading)).collect();
        bail!("no statement `{name}`; the paper has {}", known.join(", "));
    };
    if json {
        say!(o, "{}", serde_json::to_string_pretty(x)?);
        return Ok(());
    }
    say!(o, "{}\n{}\n\n{}", e.heading, e.element.statement, x.standing);
    if !x.rests_on.is_empty() {
        say!(o, "\nRests on:");
        for s in &x.rests_on {
            let how = serde_json::to_value(s.footing)?;
            let via = if s.direct { "" } else { ", through another statement" };
            say!(o, "  {}: {}{via}", s.heading, how.as_str().unwrap_or_default());
        }
    }
    for h in &x.hypotheses {
        let places: Vec<String> = h.steps.iter().map(|i| (i + 1).to_string()).collect();
        let through: Vec<String> = h.through.iter().map(|id| heading_of(a, id)).collect();
        let place = match (places.is_empty(), through.is_empty()) {
            (true, true) => "not named by the proof".to_string(),
            (false, _) => format!("enters in step {}", places.join(", ")),
            (true, false) => format!("enters through {}", through.join(", ")),
        };
        say!(o, "\n{}: {place}", h.name);
    }
    if !x.steps.is_empty() {
        say!(o, "\nThe proof:");
    }
    for (i, s) in x.steps.iter().enumerate() {
        if let Some(part) = &s.part {
            say!(o, "  {part}");
        }
        let role = s.role.map(|r| format!("[{r}] ")).unwrap_or_default();
        say!(o, "  {:>2}. {role}{}", i + 1, s.text);
    }
    if !x.notes.is_empty() {
        say!(o, "\nFor a careful reader:");
        for n in &x.notes {
            say!(o, "  {}{}", n.text, n.step.map(|i| format!(" (step {})", i + 1)).unwrap_or_default());
        }
    }
    Ok(())
}

pub fn paper(o: &mut Page, p: &kurt_corpus::Paper) {
    let mut facts: Vec<String> = Vec::new();
    facts.extend(p.venue.clone().or_else(|| p.date.clone()));
    facts.extend(p.votes.filter(|v| *v != 0).map(|v| format!("{v} votes")));
    facts.extend(p.comments.filter(|n| *n > 0).map(|n| format!("{n} comments")));
    facts.extend(p.standing.map(|s| {
        match s {
            kurt_corpus::Standing::Broken => "BROKEN, not repaired",
            kurt_corpus::Standing::Repaired => "broken, then repaired",
            kurt_corpus::Standing::Superseded => "superseded",
        }
        .to_string()
    }));
    say!(o, "{}\n    {}\n    {}", p.title, p.authors.join(", "), facts.join(" | "));
    say!(o, "    {}", p.url.as_deref().unwrap_or(&p.id));
}

pub fn comments(o: &mut Page, list: &[kurt_corpus::Comment], indent: &str) {
    for c in list {
        let about = [c.kind.as_deref(), c.anchor.as_deref()].into_iter().flatten().collect::<Vec<_>>().join(", ");
        let about = if about.is_empty() { about } else { format!(" [{about}]") };
        say!(o, "{indent}{} on {}{about}", c.by, c.at.get(..10).unwrap_or(&c.at));
        let text = if c.deleted { "(deleted)" } else { &c.text };
        for l in text.lines() {
            say!(o, "{indent}  {l}");
        }
        comments(o, &c.replies, &format!("{indent}    "));
    }
}

/// A statement as a paper would state it, checked against the knowledge
/// base: how it was read, what known results say to it, and advice.
pub fn check_statement(o: &mut Page, kb: &KnowledgeBase, text: &str, json: bool) -> anyhow::Result<()> {
    let s = kurt_paper::analyze_snippet(kb, text);
    let mut seen = std::collections::BTreeSet::new();
    let concepts: Vec<&kurt_kb::Concept> =
        s.mentions.iter().filter(|m| seen.insert(m.concept.as_str())).filter_map(|m| kb.concept(&m.concept)).collect();
    if json {
        let names: Vec<_> =
            concepts.iter().map(|c| serde_json::json!({ "id": c.id, "name": c.name, "kind": c.kind })).collect();
        let shown = serde_json::json!({
            "reading": s.check.reading,
            "checks": s.check.checks,
            "advice": s.advice,
            "concepts": names,
        });
        say!(o, "{}", serde_json::to_string_pretty(&shown)?);
        return Ok(());
    }
    if s.check.reading.is_empty() {
        say!(
            o,
            "Read as: nothing Kurt can check; no construction, assumption or relation between them was recognised."
        );
    } else {
        say!(o, "Read as: {}", read_as(&s.check.reading));
    }
    if !concepts.is_empty() {
        say!(
            o,
            "Concepts: {}",
            concepts.iter().map(|c| format!("{} ({})", c.name, c.id)).collect::<Vec<_>>().join(", ")
        );
    }
    if !s.check.checks.is_empty() {
        say!(o, "\nAgainst the knowledge base:");
    }
    for k in &s.check.checks {
        say!(o, "  [{}] {}", status(k.status), k.note);
        if let Some(p) = &k.proof {
            proof(o, p, "    ");
        }
    }
    if s.check.checks.is_empty() && !s.check.reading.is_empty() {
        say!(o, "\nThe knowledge base neither confirms nor contradicts it.");
    }
    if !s.advice.is_empty() {
        say!(o, "\nAdvice:");
    }
    for x in &s.advice {
        say!(o, "  [{:?}] {}: {}", x.severity, x.title, x.text);
    }
    Ok(())
}

/// Papers found in the library, `offset` of them passed over.
pub fn found(o: &mut Page, r: &kurt_corpus::SearchResults, offset: usize) {
    match r.hits.len() {
        n if n > 0 && (offset > 0 || n < r.total) => {
            say!(o, "{} results, {} to {} shown", r.total, offset + 1, offset + n);
        }
        _ => say!(o, "{} results", r.total),
    }
    for h in &r.hits {
        paper(o, &h.paper);
    }
}

/// One paper of the library: how it stands to others, the questions asked of
/// it, its tags and abstract.
pub fn paper_page(o: &mut Page, c: &kurt_corpus::Corpus, p: &kurt_corpus::Paper) {
    paper(o, p);
    for r in &p.relations {
        let evidence = r.evidence.as_deref().map(|e| format!(" ({e})")).unwrap_or_default();
        say!(o, "    {}{evidence}", r.describe());
    }
    for x in c.concerns.iter().filter(|x| Some(x.paper) == p.snark_express_id) {
        say!(o, "    open {} at {}: {}", x.kind, x.anchor.as_deref().unwrap_or("no place given"), x.text);
    }
    if !p.tags.is_empty() {
        say!(o, "    tags: {}", p.tags.join(", "));
    }
    if !p.summary.is_empty() {
        say!(o, "\n{}", p.summary);
    }
}

/// Papers broken and not repaired, and questions asked of papers that nobody
/// has answered.
pub fn open_problems(o: &mut Page, c: &kurt_corpus::Corpus, tag: Option<&str>) {
    let found = c.open_problems(tag);
    say!(o, "{} papers broken and not repaired", found.broken.len());
    for p in &found.broken {
        paper(o, p);
        for r in p.relations.iter().filter(|r| r.direction == "in" && r.kind == "breaks") {
            say!(o, "    {}", r.describe());
        }
    }
    say!(o, "\n{} questions without an answer", found.concerns.len());
    for x in &found.concerns {
        let place = x.concern.anchor.as_deref().map(|a| format!(", {a}")).unwrap_or_default();
        say!(o, "{}{place}\n    {}: {}", x.paper.title, x.concern.kind, x.concern.text);
    }
}
