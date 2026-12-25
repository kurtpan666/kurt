//! `kurt`: the command line of Kurt, a cryptographic research assistant.

mod explain;

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, bail};
use clap::{Parser, Subcommand};
use kurt_kb::nl::Intent;
use kurt_kb::verdict::{self, Decision, Named};
use kurt_kb::{KnowledgeBase, reason};

#[derive(Parser, Debug)]
#[command(
    name = "kurt",
    version,
    about = "Kurt, a workbench for reading, writing and verifying cryptography papers. Every answer comes with a certificate the kernel has checked.",
    long_about = None,
)]
struct Cli {
    /// Extra knowledge-base files to load (a directory of `.kl` and `.toml` files).
    #[arg(long, global = true, env = "KURT_KB")]
    kb: Option<PathBuf>,
    /// Where Kurt keeps builds, caches and the corpus.
    #[arg(long, global = true, env = "KURT_DATA")]
    data_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Ask a question in English or as a Kurt Logic query.
    Ask {
        question: String,
        /// A hypothesis, e.g. `"P = NP"` or `holds(io)` (repeatable).
        #[arg(long = "assume", short = 'a')]
        assume: Vec<String>,
        #[arg(long, default_value_t = 20)]
        limit: usize,
        /// Say what each answer rests on: the results and hypotheses it
        /// cannot do without.
        #[arg(long)]
        evidence: bool,
        /// Print the full JSON response (certificates included).
        #[arg(long)]
        json: bool,
    },
    /// Export the certificate of a derivable atom to a proof assistant.
    Export {
        atom: String,
        /// A hypothesis, e.g. `"P = NP"` or `holds(io)` (repeatable).
        #[arg(long = "assume", short = 'a')]
        assume: Vec<String>,
        /// coq, lean or isabelle.
        #[arg(long, default_value = "coq")]
        target: String,
        /// Also have the proof assistant check it.
        #[arg(long)]
        run: bool,
    },
    /// Re-check a certificate (JSON) with the kernel.
    Check { certificate: PathBuf },
    /// Analyse a paper: a PDF or its LaTeX source.
    Analyze {
        paper: PathBuf,
        /// Read one statement closely, e.g. `"Theorem 3.2"`: what it rests
        /// on, and its proof sentence by sentence.
        #[arg(long)]
        read: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Have Claude explain the main proof of a paper, in a LaTeX file beside
    /// it. Costs money, and says first how much.
    Explain(explain::Options),
    /// Check game-hopping proofs written in the `.hop` language.
    Games {
        file: PathBuf,
        #[arg(long)]
        json: bool,
        /// Print the EasyCrypt skeleton.
        #[arg(long)]
        easycrypt: bool,
        /// Print the SMT-LIB check of the claimed bound.
        #[arg(long)]
        smt: bool,
    },
    /// Compile an Alice-and-Bob protocol description to ProVerif, Tamarin and Verifpal.
    Protocol {
        file: PathBuf,
        /// Write the models to this directory instead of printing them.
        #[arg(long)]
        out: Option<PathBuf>,
        /// Run the installed tools on the models.
        #[arg(long)]
        run: bool,
    },
    /// List the formal verification tools and which are installed.
    Tools {
        #[arg(long)]
        json: bool,
    },
    /// The paper corpus (news.snark.express and other sources).
    Corpus {
        #[command(subcommand)]
        command: CorpusCommand,
    },
    /// The knowledge base.
    Kb {
        #[command(subcommand)]
        command: KbCommand,
    },
}

#[derive(Subcommand, Debug)]
enum CorpusCommand {
    /// Fetch papers from news.snark.express (or another site).
    Sync {
        #[arg(long, default_value = kurt_corpus::SNARK_EXPRESS)]
        url: String,
        /// Fill in abstracts from arXiv and ePrint landing pages.
        #[arg(long)]
        enrich: bool,
        /// Another address of the SNARK Express API, e.g. a local server.
        #[arg(long, env = "KURT_SNARK_EXPRESS_API")]
        api: Option<String>,
    },
    /// Search the corpus; without words, list it. The last word may be
    /// unfinished, and "quoted words" must occur as they stand.
    Search {
        #[arg(default_value = "")]
        query: String,
        #[arg(long)]
        area: Option<String>,
        #[arg(long)]
        topic: Option<String>,
        /// A tag of SNARK Express; papers under narrower tags count.
        #[arg(long)]
        tag: Option<String>,
        /// A venue ("CRYPTO 2025") or all its years ("CRYPTO").
        #[arg(long)]
        venue: Option<String>,
        #[arg(long)]
        author: Option<String>,
        /// broken, repaired, superseded, questioned, discussed, undiscussed or bibliography.
        #[arg(long, value_parser = word::<kurt_corpus::Show>)]
        show: Option<kurt_corpus::Show>,
        /// relevance, newest, oldest, hot, added, active or top.
        #[arg(long, value_parser = word::<kurt_corpus::Sort>, default_value = "relevance")]
        sort: kurt_corpus::Sort,
        #[arg(long, default_value_t = 10)]
        limit: usize,
    },
    /// Show a paper, named by a link, an ePrint number, an arXiv identifier or `#123` on SNARK Express.
    Show {
        paper: String,
        /// Also read its discussion on SNARK Express.
        #[arg(long)]
        comments: bool,
    },
    /// Print the BibTeX entry of a paper.
    Cite { paper: String },
    /// Papers broken and not repaired, and questions nobody has answered.
    Open {
        #[arg(long)]
        tag: Option<String>,
    },
    /// Import a saved feed, API response or page.
    Import { file: PathBuf },
    /// Corpus statistics.
    Stats,
}

#[derive(Subcommand, Debug)]
enum KbCommand {
    /// Size and digest of the knowledge base.
    Stats,
    /// Consistency and hygiene checks.
    Lint,
    /// Everything known about a concept.
    Concept { id: String },
}

/// Reads the name of a variant as the API spells it.
fn word<T: serde::de::DeserializeOwned>(s: &str) -> Result<T, String> {
    serde_json::from_value(serde_json::Value::String(s.to_lowercase())).map_err(|e| e.to_string())
}

fn data_dir(cli: &Cli) -> PathBuf {
    if let Some(d) = &cli.data_dir {
        return d.clone();
    }
    if let Some(x) = std::env::var_os("XDG_DATA_HOME") {
        return PathBuf::from(x).join("kurt");
    }
    if cfg!(target_os = "windows")
        && let Some(a) = std::env::var_os("APPDATA")
    {
        return PathBuf::from(a).join("kurt");
    }
    if let Some(h) = std::env::var_os("HOME") {
        if cfg!(target_os = "macos") {
            return PathBuf::from(h).join("Library/Application Support/kurt");
        }
        return PathBuf::from(h).join(".local/share/kurt");
    }
    PathBuf::from("kurt-data")
}

fn load_kb(cli: &Cli) -> anyhow::Result<KnowledgeBase> {
    Ok(match &cli.kb {
        Some(d) => KnowledgeBase::load_with_extra(d)?,
        None => KnowledgeBase::load()?,
    })
}

/// `kurt … | head` closes the pipe when it has read enough, which is no
/// error.
fn stop_with_the_reader() {
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        let text = panic.payload().downcast_ref::<String>().map_or("", String::as_str);
        if text.starts_with("failed printing to stdout") && text.contains("Broken pipe") {
            std::process::exit(0);
        }
        usual(panic);
    }));
}

fn main() -> anyhow::Result<()> {
    stop_with_the_reader();
    let cli = Cli::parse();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "kurt=info,kurt_engine=info".into()),
        )
        .with_target(false)
        .init();
    let command = &cli.command;
    match command {
        Command::Ask { question, assume, limit, evidence, json } => {
            ask(&cli, question, assume, *limit, *evidence, *json)
        }
        Command::Export { atom, assume, target, run } => export(&cli, atom, assume, target, *run),
        Command::Check { certificate } => check(&cli, certificate),
        Command::Analyze { paper, read, json } => analyze(&cli, paper, read.as_deref(), *json),
        Command::Explain(options) => explain::run(options, &load_kb(&cli)?, &data_dir(&cli)),
        Command::Games { file, json, easycrypt, smt } => games(file, *json, *easycrypt, *smt),
        Command::Protocol { file, out, run } => protocol(file, out.as_deref(), *run),
        Command::Tools { json } => tools(*json),
        Command::Corpus { command } => corpus(&cli, command),
        Command::Kb { command } => kb(&cli, command),
    }
}

fn print_proof(p: &reason::Proof, indent: &str) {
    let status = if p.verified {
        let digest = p.kernel.as_ref().map(|k| k.digest.clone()).unwrap_or_default();
        format!("kernel-checked, certificate {}", &digest[..digest.len().min(16)])
    } else {
        format!("NOT VERIFIED: {}", p.error.clone().unwrap_or_default())
    };
    println!("{indent}{} [{status}{}]", p.pretty, if p.conditional { ", conditional on the hypotheses" } else { "" });
    for line in p.text.lines() {
        println!("{indent}  {line}");
    }
    if !p.citations.is_empty() {
        println!("{indent}  sources: {}", p.citations.join(", "));
    }
}

/// The hypotheses given with `--assume`, in words or as atoms.
fn assumptions(kb: &KnowledgeBase, given: &[String]) -> anyhow::Result<Vec<kurt_kernel::Term>> {
    let mut out = Vec::new();
    for text in given {
        let read = kurt_kb::nl::read_assumptions(kb, text).map_err(|part| {
            anyhow::anyhow!("could not read the assumption `{part}`; try \"P = NP\", \"LWE is easy\" or `holds(io)`")
        })?;
        out.extend(read);
    }
    Ok(out)
}

fn ask(cli: &Cli, question: &str, assume: &[String], limit: usize, evidence: bool, json: bool) -> anyhow::Result<()> {
    let kb = load_kb(cli)?;
    let interp = kurt_kb::nl::interpret(&kb, question);
    let mut hyps: Vec<String> = assumptions(&kb, assume)?.iter().map(|h| h.pretty()).collect();
    hyps.extend(interp.hypotheses.iter().cloned());
    if let (Intent::Explain { of }, false) = (&interp.intent, json) {
        println!("Read as: {}", interp.reading);
        return describe(&kb, of);
    }
    let Some(query) = interp.query.clone() else {
        if !matches!(interp.intent, Intent::Worlds | Intent::WhatIf) {
            if !json && papers_for(cli, &kb, question)? {
                return Ok(());
            }
            bail!("could not read the question; name what it is about, or write a query such as `implies(owf, X)`");
        }
        let found = verdict::scenario(&kb, &kb.model_with(&reason::parse_hypotheses(&hyps)?)?);
        if json {
            let answer = serde_json::json!({ "interpretation": interp, "scenario": found });
            println!("{}", serde_json::to_string_pretty(&answer)?);
        } else {
            println!("Read as: {}", interp.reading);
            print_scenario(&found, interp.intent == Intent::Worlds);
        }
        return Ok(());
    };
    let r = reason::ask(&kb, &query, &hyps, limit)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&serde_json::json!({ "interpretation": interp, "response": r }))?);
        return Ok(());
    }
    println!("Read as: {}", interp.reading);
    println!("Query:   {query}");
    if !hyps.is_empty() {
        println!("Assuming: {}", hyps.join(", "));
    }
    for c in &r.contradictions {
        println!("\nThe hypotheses are inconsistent with the knowledge base:");
        print_proof(c, "  ");
    }
    println!();
    if let (Some(decision), Some(around), true) = (r.decision, &r.around, r.answers.is_empty()) {
        return print_around(&kb, decision, around, &hyps, evidence);
    }
    if r.answers.is_empty() {
        println!("Nothing known.");
    }
    for (i, a) in r.answers.iter().enumerate() {
        let b: Vec<String> = a.bindings.iter().map(|(v, b)| format!("{v} = {}", b.label)).collect();
        if b.is_empty() {
            println!("Yes.");
        } else {
            println!("{}. {}", i + 1, b.join(", "));
        }
        for p in &a.proofs {
            print_proof(p, "   ");
            if evidence {
                print_evidence(&kb, &p.goal, &hyps, "     ")?;
            }
        }
    }
    if r.truncated {
        println!("(more answers exist; raise --limit)");
    }
    // What a construction rests on that is secure.
    print_sides(r.around.iter().flat_map(|a| &a.sides));
    Ok(())
}

/// What the knowledge base says about a concept.
fn describe(kb: &KnowledgeBase, id: &str) -> anyhow::Result<()> {
    let card = kurt_kb::card::card(kb, id).with_context(|| format!("no concept `{id}`"))?;
    println!("\n{}\n{}", card.concept.name, card.concept.summary);
    if !card.references.is_empty() {
        println!();
    }
    for r in &card.references {
        println!("[{}] {}", r.key, r.citation());
    }
    println!("\nMore: kurt kb concept {id}");
    Ok(())
}

fn library(cli: &Cli, kb: &KnowledgeBase) -> kurt_corpus::Corpus {
    let (c, trouble) = kurt_corpus::Corpus::recover(&data_dir(cli).join("corpus.json"), kb);
    if let Some(e) = trouble {
        eprintln!("{e}\nThe papers of SNARK Express come back with: kurt corpus sync");
    }
    c
}

/// Papers of the library on a question that the knowledge base cannot read.
/// Whether there are any.
fn papers_for(cli: &Cli, kb: &KnowledgeBase, question: &str) -> anyhow::Result<bool> {
    let c = library(cli, kb);
    let q = kurt_corpus::SearchQuery { q: question.into(), question: true, limit: Some(5), ..Default::default() };
    let hits = c.search(Some(kb), &q).hits;
    if !hits.is_empty() {
        println!("This is no question for the knowledge base. Papers that may help:\n");
    }
    for h in &hits {
        print_paper(&h.paper);
    }
    Ok(!hits.is_empty())
}

fn named(items: &[Named]) -> String {
    let one =
        |n: &Named| if n.cite.is_empty() { n.name.clone() } else { format!("{} [{}]", n.name, n.cite.join(", ")) };
    items.iter().map(one).collect::<Vec<_>>().join("; ")
}

fn print_sides<'a>(sides: impl IntoIterator<Item = &'a verdict::Side>) {
    for s in sides {
        let more = if s.more > 0 { format!("; and {} more", s.more) } else { String::new() };
        println!("\n{}: {}{more}", s.heading, named(&s.items));
    }
}

/// No, or not known: what speaks against it, what is known around it, and
/// what would settle it.
fn print_around(
    kb: &KnowledgeBase,
    decision: Decision,
    around: &verdict::Around,
    hyps: &[String],
    evidence: bool,
) -> anyhow::Result<()> {
    println!(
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
        print_proof(p, "   ");
        if evidence {
            print_evidence(kb, &p.goal, hyps, "     ")?;
        }
    }
    for t in &around.together {
        println!("\nTogether with {}: {} [{}]", named(&t.with), t.text, t.cite.join(", "));
    }
    print_sides(&around.sides);
    for q in &around.open {
        println!("\nOpen question: {}. {}", q.name, q.summary);
        if !q.barriers.is_empty() {
            println!("  in the way: {}", named(&q.barriers));
        }
    }
    let settles = verdict::settles(kb, &around.goal, &reason::parse_hypotheses(hyps)?)?;
    if !settles.is_empty() {
        println!("\nWhat would settle it:");
        for s in settles {
            let word = if s.decision == Decision::Yes { "yes" } else { "no" };
            println!("  {word}, if {} [{}]", s.text, s.cite.join(", "));
        }
    }
    Ok(())
}

fn print_scenario(s: &verdict::Scenario, about_worlds: bool) {
    for c in &s.contradictions {
        println!("\nThe hypotheses are inconsistent with the knowledge base:");
        print_proof(c, "  ");
    }
    let list = |heading: &str, items: &[Named]| {
        if !items.is_empty() {
            println!("\n{heading}: {}", named(items));
        }
    };
    let decided = s.worlds.iter().any(|w| w.excluded.is_some() || w.at_least.is_some());
    if !about_worlds {
        let lists = [&s.apart, &s.stand, &s.secure, &s.fall, &s.lose];
        let nothing = lists.iter().all(|l| l.is_empty()) && s.equal.is_empty();
        if nothing && !decided {
            println!("\nNothing that Kurt can derive.");
        }
        for set in &s.equal {
            println!(
                "\nOne and the same class: {}",
                set.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join(" = ")
            );
        }
        list("Different classes", &s.apart);
        list("These exist or hold", &s.stand);
        list("These are proven secure", &s.secure);
        list("These do not exist or hold", &s.fall);
        list("These lose their proof of security", &s.lose);
    }
    if about_worlds || decided {
        println!();
        for w in &s.worlds {
            let (standing, why) = match (&w.excluded, &w.at_least) {
                (Some(p), _) => ("excluded", format!(" [{}]", p.citations.join(", "))),
                (None, Some(_)) => ("at least this", String::new()),
                (None, None) => ("possible", String::new()),
            };
            println!("{:13} {standing}{}", w.name, if why == " []" { "" } else { &why });
        }
    }
}

/// What an answer hangs on: each result and hypothesis, asked for again
/// without it.
fn print_evidence(kb: &KnowledgeBase, goal: &kurt_kernel::Term, hyps: &[String], indent: &str) -> anyhow::Result<()> {
    let Some(e) = kurt_kb::evidence::evidence(kb, goal, &reason::parse_hypotheses(hyps)?)? else { return Ok(()) };
    println!("{indent}Rests on:");
    for r in &e.results {
        let role = if r.essential {
            "the answer hangs on it".to_string()
        } else {
            format!("can do without it, by [{}]", r.instead.join("], ["))
        };
        println!("{indent}  [{}] for {}; {role}", r.key, r.used_for.join("; "));
    }
    for h in &e.hypotheses {
        println!("{indent}  assumed: {}; {}", h.text, if h.needed { "needed" } else { "not needed" });
    }
    for u in &e.unproven {
        println!("{indent}  not a theorem ({:?}): {}", u.status, u.text);
    }
    Ok(())
}

fn export(cli: &Cli, atom: &str, assume: &[String], target: &str, run: bool) -> anyhow::Result<()> {
    let kb = load_kb(cli)?;
    let target: kurt_formal::Target = serde_json::from_value(serde_json::Value::String(target.to_lowercase()))
        .context("target is coq, lean or isabelle")?;
    let hyps = assumptions(&kb, assume)?;
    let model = kb.model_with(&hyps)?;
    let goal = kurt_kernel::Term::parse(atom).map_err(|e| anyhow::anyhow!("{e}"))?;
    let id = model.lookup(&goal).with_context(|| format!("`{atom}` is not derivable"))?;
    let cert = model.certificate(id);
    let text = kurt_formal::export_certificate(kb.theory(), &cert, target)?;
    if !run {
        println!("{text}");
        return Ok(());
    }
    let r = kurt_formal::run_tool(
        target.tool(),
        &[(target.file_name().into(), text)],
        target.file_name(),
        Duration::from_secs(300),
    )?;
    println!("{}: {:?}", r.tool, r.verdict);
    print!("{}{}", r.stdout, r.stderr);
    Ok(())
}

fn check(cli: &Cli, path: &Path) -> anyhow::Result<()> {
    let kb = load_kb(cli)?;
    let text = std::fs::read_to_string(path)?;
    let cert: kurt_kernel::Certificate = serde_json::from_str(&text)?;
    match kb.check(&cert) {
        Ok(c) => {
            println!("verified: {} ({} lines, depth {}, certificate {})", c.goal.pretty(), c.lines, c.depth, c.digest);
            Ok(())
        }
        Err(e) => bail!("the certificate does not check: {e}"),
    }
}

fn analyze(cli: &Cli, paper: &Path, read: Option<&str>, json: bool) -> anyhow::Result<()> {
    let kb = load_kb(cli)?;
    let is_tex = paper.extension().is_some_and(|e| e == "tex");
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
        kurt_paper::analyze_tex(&kb, &doc, &kurt_paper::paper_id(text.as_bytes()))
    } else {
        let bytes = std::fs::read(paper).with_context(|| format!("reading {}", paper.display()))?;
        let text = kurt_paper::extract(&bytes)?;
        kurt_paper::analyze(&kb, &text, &kurt_paper::paper_id(&bytes))
    };
    if let Some(name) = read {
        return read_closely(&a, name, json);
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&a)?);
        return Ok(());
    }
    println!("{}\n{}", a.title, a.authors.join(", "));
    if is_tex {
        println!("{} words, read from the LaTeX source", a.words);
    } else {
        println!("{} pages, {} words, text by {}", a.pages, a.words, a.extraction);
    }
    println!("\nStructure: {} sections, {} numbered statements", a.sections.len(), a.elements.len());
    for e in &a.elements {
        let place = match &e.element.anchor {
            Some(at) => format!("line {}", at.line),
            None => format!("p. {}", e.element.page),
        };
        let bare = e.element.kind.is_provable() && e.element.proof.is_none();
        println!("  {} ({place}){}", e.heading, if bare { "  [no proof found]" } else { "" });
    }
    println!("\nConcepts:");
    for c in a.concepts.iter().take(25) {
        println!("  {} ({}) x{}", c.name, c.kind.as_str(), c.count);
    }
    if a.claims.iter().any(|c| !c.checks.is_empty()) {
        println!("\nClaims checked against the knowledge base:");
        for c in a.claims.iter().filter(|c| !c.checks.is_empty()) {
            println!("  {}, read as: {}", heading_of(&a, &c.claim.element), read_as(&c.reading));
            for k in &c.checks {
                let status = match k.status {
                    kurt_paper::CheckStatus::Known => "known",
                    kurt_paper::CheckStatus::Separated => "ruled out",
                    kurt_paper::CheckStatus::Open => "open",
                };
                println!("    [{status}] {}", k.note);
            }
        }
    }
    if !a.game_sketches.is_empty() {
        println!("\nSequences of games:");
        for g in &a.game_sketches {
            let verdict = match &g.check {
                Some(c) => match c.claim_holds {
                    Some(true) => format!("the hops add up to {}, which the claimed bound covers", c.derived),
                    Some(false) => format!("the hops add up to {}, which the claimed bound does NOT cover", c.derived),
                    None => format!("the hops add up to {}", c.derived),
                },
                None => "not every hop could be read".to_string(),
            };
            println!("  {}: {} ({} of {} hops read); {verdict}", g.element, g.games.join(" -> "), g.hops_read, g.hops);
        }
    }
    if !a.reading.notes.is_empty() {
        println!("\nFor a careful reader (more with --read \"Theorem 1\"):");
        for n in &a.reading.notes {
            println!("  {}: {}", heading_of(&a, &n.element), n.text);
        }
    }
    if !a.advice.is_empty() {
        println!("\nAdvice:");
        for x in &a.advice {
            println!("  [{:?}] {}: {}", x.severity, x.title, x.text);
        }
    }
    for w in &a.warnings {
        println!("warning: {w}");
    }
    Ok(())
}

/// The pieces of a claim on one line: "DDH ⇒ ElGamal encryption: IND-CPA".
fn read_as(pieces: &[kurt_paper::Piece]) -> String {
    let mut out = String::new();
    for p in pieces {
        if !out.is_empty() && !matches!(p.text.as_str(), "," | ":") {
            out.push(' ');
        }
        out.push_str(&if p.tag { format!("[{}]", p.text) } else { p.text.clone() });
    }
    out
}

fn heading_of(a: &kurt_paper::PaperAnalysis, id: &str) -> String {
    a.elements.iter().find(|e| e.element.id == id).map_or_else(|| id.to_string(), |e| e.heading.clone())
}

/// One statement: what it rests on, and its proof sentence by sentence.
fn read_closely(a: &kurt_paper::PaperAnalysis, name: &str, json: bool) -> anyhow::Result<()> {
    let id = name.trim().to_lowercase().replace(' ', "-");
    let Some((e, x)) = a.elements.iter().find(|e| e.element.id == id).zip(a.reading.statements.get(&id)) else {
        let known: Vec<&str> = a.reading.statements.keys().map(String::as_str).collect();
        bail!("no statement `{name}`; the paper has {}", known.join(", "));
    };
    if json {
        println!("{}", serde_json::to_string_pretty(x)?);
        return Ok(());
    }
    println!("{}\n{}\n\n{}", e.heading, e.element.statement, x.standing);
    if !x.rests_on.is_empty() {
        println!("\nRests on:");
        for s in &x.rests_on {
            let how = serde_json::to_value(s.footing)?;
            let via = if s.direct { "" } else { ", through another statement" };
            println!("  {}: {}{via}", s.heading, how.as_str().unwrap_or_default());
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
        println!("\n{}: {place}", h.name);
    }
    if !x.steps.is_empty() {
        println!("\nThe proof:");
    }
    for (i, s) in x.steps.iter().enumerate() {
        if let Some(part) = &s.part {
            println!("  {part}");
        }
        let role = s.role.map(|r| format!("[{r}] ")).unwrap_or_default();
        println!("  {:>2}. {role}{}", i + 1, s.text);
    }
    if !x.notes.is_empty() {
        println!("\nFor a careful reader:");
        for n in &x.notes {
            println!("  {}{}", n.text, n.step.map(|i| format!(" (step {})", i + 1)).unwrap_or_default());
        }
    }
    Ok(())
}

fn games(file: &Path, json: bool, easycrypt: bool, smt: bool) -> anyhow::Result<()> {
    let src = std::fs::read_to_string(file)?;
    let reports =
        kurt_games::check_source(&src).map_err(|e| anyhow::anyhow!("{}:{}: {}", file.display(), e.line, e.message))?;
    if json {
        println!("{}", serde_json::to_string_pretty(&reports)?);
        return Ok(());
    }
    for r in &reports {
        println!("{}{}", r.name, r.title.as_ref().map(|t| format!(": {t}")).unwrap_or_default());
        println!("  chain: {}", r.chain.join(" -> "));
        println!("  advantage <= {}", r.derived);
        println!(
            "  {}",
            match r.negligibility {
                kurt_games::Negligibility::Negligible => "negligible",
                kurt_games::Negligibility::Conditional => "negligible only under sub-exponential hardness",
                kurt_games::Negligibility::NotNegligible => "not negligible",
            }
        );
        if let Some(c) = &r.claim {
            let rest = c.residual.as_deref().map(|x| format!(", short of {x}")).unwrap_or_default();
            println!("  claim {}: {}{rest}", c.claim, if c.holds { "holds" } else { "NOT shown" });
        }
        if !r.planted.is_empty() {
            let noticed = r.planted.iter().filter(|p| p.noticed).count();
            println!("  planted errors: {noticed} of {} noticed", r.planted.len());
            for p in r.planted.iter().filter(|p| !p.noticed) {
                println!("    line {}: {}: {}", p.line, p.error, p.meaning.as_deref().unwrap_or("unnoticed"));
            }
        }
        if let Some(m) = &r.margins {
            print_margins(m);
        }
        if let Some(c) = &r.concrete {
            println!("  at the numbers given the bound is 2^{:.1}", c.log2_bound);
        }
        println!("  still to be proved:");
        for s in &r.steps {
            println!("    line {}: {}", s.line, s.lemma);
        }
        for w in &r.warnings {
            println!("  warning: {w}");
        }
        if easycrypt {
            println!("\n{}", r.easycrypt);
        }
        if smt && let Some(s) = &r.smtlib {
            println!("\n{s}");
        }
    }
    Ok(())
}

fn print_margins(m: &kurt_games::Margins) {
    match (m.level, m.margin) {
        (Some(l), Some(d)) => println!("  level: {l:.1} bits, {:+.1} against the target of {}", d, m.target),
        _ => println!("  level: no amount of work helps the attacker"),
    }
    for t in &m.terms {
        let on = if t.problems.is_empty() { "search".to_string() } else { t.problems.join(", ") };
        let loss = t.loss.map(|l| format!(", loses {l:.1} bits")).unwrap_or_default();
        let place = if t.binds { "decides the level".to_string() } else { format!("{:.1} bits to spare", t.reserve) };
        println!("    {:6.1}  {} ({on}{loss}): {place}", t.level, t.term);
    }
    if let Some(e) = m.online {
        println!("  online error: 2^{e:.1}, however much the attacker computes");
    }
    for n in &m.needs {
        let what = if n.problem { format!("the price of {}", n.name) } else { n.name.clone() };
        println!("  to reach the target: {what} from {} to {}", n.now, n.needed);
    }
    for t in &m.stuck {
        println!("  no parameter of the proof makes {t} small enough");
    }
}

fn protocol(file: &Path, out: Option<&Path>, run: bool) -> anyhow::Result<()> {
    let src = std::fs::read_to_string(file)?;
    let m = kurt_formal::compile_protocol(&src)
        .map_err(|e| anyhow::anyhow!("{}:{}: {}", file.display(), e.line, e.message))?;
    let mut files = vec![
        (format!("{}.pv", m.name), "proverif", m.proverif.clone()),
        (format!("{}.spthy", m.name), "tamarin", m.tamarin.clone()),
    ];
    if let Some(v) = &m.verifpal {
        files.push((format!("{}.vp", m.name), "verifpal", v.clone()));
    } else if let Some(e) = &m.verifpal_error {
        eprintln!("Verifpal: not expressible ({e})");
    }
    match out {
        Some(dir) => {
            std::fs::create_dir_all(dir)?;
            for (name, _, text) in &files {
                std::fs::write(dir.join(name), text)?;
                println!("wrote {}", dir.join(name).display());
            }
        }
        None if !run => {
            for (name, _, text) in &files {
                println!("==== {name}\n{text}");
            }
        }
        None => {}
    }
    if run {
        for (name, tool, text) in &files {
            match kurt_formal::run_tool(tool, &[(name.clone(), text.clone())], name, Duration::from_secs(600)) {
                Ok(r) => {
                    println!("{tool}: {:?}", r.verdict);
                    for i in &r.items {
                        println!("  {}", serde_json::to_string(i)?);
                    }
                }
                Err(e) => println!("{tool}: {e}"),
            }
        }
    }
    Ok(())
}

fn tools(json: bool) -> anyhow::Result<()> {
    let status = kurt_formal::detect_all();
    if json {
        println!("{}", serde_json::to_string_pretty(&status)?);
        return Ok(());
    }
    for t in kurt_formal::TOOLS.iter() {
        let s = status.iter().find(|s| s.id == t.id);
        let state = match s {
            Some(s) if s.available => format!("installed {}", s.version.clone().unwrap_or_default()),
            _ => "not installed".to_string(),
        };
        println!("{:<12} {:<34} {}", t.id, t.name, state);
    }
    Ok(())
}

fn corpus(cli: &Cli, cmd: &CorpusCommand) -> anyhow::Result<()> {
    let kb = load_kb(cli)?;
    let path = data_dir(cli).join("corpus.json");
    let mut c = library(cli, &kb);
    match cmd {
        CorpusCommand::Sync { url, enrich, api } => {
            let f = kurt_corpus::default_fetcher(Duration::from_secs(30));
            let opts = kurt_corpus::SyncOptions::default();
            let mut s = kurt_corpus::snarkexpress::sync_any(f.as_ref(), url, api.as_deref(), &opts);
            if *enrich {
                let r = kurt_corpus::enrich(f.as_ref(), &mut s.papers, 200, Duration::from_millis(300));
                println!("enriched {} of {} papers", r.enriched, r.requested);
            }
            for a in &s.attempts {
                let what = match &a.error {
                    Some(e) => e.to_string(),
                    None => format!("{:?}, {} papers", a.format, a.papers),
                };
                println!("  {} : {what}", a.url);
            }
            let stats = c.apply(&kb, &s);
            c.save(&path)?;
            println!("{}", s.summary());
            for w in &s.warnings {
                println!("incomplete: {w}");
            }
            println!(
                "{} added, {} updated, {} removed; the corpus has {} papers",
                stats.added,
                stats.updated,
                stats.removed,
                c.len()
            );
            if s.papers.is_empty() {
                bail!("nothing was received");
            }
        }
        CorpusCommand::Search { query, area, topic, tag, venue, author, show, sort, limit } => {
            let q = kurt_corpus::SearchQuery {
                q: query.clone(),
                area: area.clone(),
                topic: topic.clone(),
                tag: tag.clone(),
                venue: venue.clone(),
                author: author.clone(),
                show: *show,
                sort: *sort,
                limit: Some(*limit),
                ..Default::default()
            };
            let r = c.search(Some(&kb), &q);
            println!("{} results", r.total);
            for h in &r.hits {
                print_paper(&h.paper);
            }
        }
        CorpusCommand::Show { paper, comments } => {
            let p = c.resolve(paper).with_context(|| format!("no paper `{paper}` in the corpus"))?;
            print_paper(p);
            for r in &p.relations {
                let evidence = r.evidence.as_deref().map(|e| format!(" ({e})")).unwrap_or_default();
                println!("    {}{evidence}", r.describe());
            }
            for x in c.concerns.iter().filter(|x| Some(x.paper) == p.snark_express_id) {
                println!("    open {} at {}: {}", x.kind, x.anchor.as_deref().unwrap_or("no place given"), x.text);
            }
            if !p.tags.is_empty() {
                println!("    tags: {}", p.tags.join(", "));
            }
            if !p.summary.is_empty() {
                println!("\n{}", p.summary);
            }
            if let (true, Some(n)) = (*comments, p.snark_express_id) {
                let f = kurt_corpus::default_fetcher(Duration::from_secs(20));
                let api = kurt_corpus::snarkexpress::api_from_env();
                println!();
                print_comments(&kurt_corpus::snarkexpress::discussion(f.as_ref(), api.as_deref(), n)?, "");
            }
        }
        CorpusCommand::Cite { paper } => {
            let p = c.resolve(paper).with_context(|| format!("no paper `{paper}` in the corpus"))?;
            println!("{}", kurt_corpus::bibtex::entry(p, &kurt_corpus::bibtex::suggest_key(p, |_| false)));
        }
        CorpusCommand::Open { tag } => {
            let o = c.open_problems(tag.as_deref());
            println!("{} papers broken and not repaired", o.broken.len());
            for p in &o.broken {
                print_paper(p);
                for r in p.relations.iter().filter(|r| r.direction == "in" && r.kind == "breaks") {
                    println!("    {}", r.describe());
                }
            }
            println!("\n{} questions without an answer", o.concerns.len());
            for x in &o.concerns {
                let place = x.concern.anchor.as_deref().map(|a| format!(", {a}")).unwrap_or_default();
                println!("{}{place}\n    {}: {}", x.paper.title, x.concern.kind, x.concern.text);
            }
        }
        CorpusCommand::Import { file } => {
            let text = std::fs::read_to_string(file)?;
            let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let (parsed, stats) = c.import(&kb, &text, None, &name);
            c.save(&path)?;
            println!(
                "{:?}: {} records, {} added, {} updated",
                parsed.format,
                parsed.papers.len(),
                stats.added,
                stats.updated
            );
        }
        CorpusCommand::Stats => println!("{}", serde_json::to_string_pretty(&c.stats(&kb))?),
    }
    Ok(())
}

fn print_paper(p: &kurt_corpus::Paper) {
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
    println!("{}\n    {}\n    {}", p.title, p.authors.join(", "), facts.join(" | "));
    println!("    {}", p.url.as_deref().unwrap_or(&p.id));
}

fn print_comments(list: &[kurt_corpus::Comment], indent: &str) {
    for c in list {
        let about = [c.kind.as_deref(), c.anchor.as_deref()].into_iter().flatten().collect::<Vec<_>>().join(", ");
        let about = if about.is_empty() { about } else { format!(" [{about}]") };
        println!("{indent}{} on {}{about}", c.by, c.at.get(..10).unwrap_or(&c.at));
        let text = if c.deleted { "(deleted)" } else { &c.text };
        for l in text.lines() {
            println!("{indent}  {l}");
        }
        print_comments(&c.replies, &format!("{indent}    "));
    }
}

fn kb(cli: &Cli, cmd: &KbCommand) -> anyhow::Result<()> {
    let kb = load_kb(cli)?;
    match cmd {
        KbCommand::Stats => println!("{}", serde_json::to_string_pretty(&kb.stats())?),
        KbCommand::Lint => {
            let issues = kurt_kb::lint::lint(&kb);
            for i in &issues {
                println!("{}", serde_json::to_string(i)?);
            }
            println!("{} issues", issues.len());
        }
        KbCommand::Concept { id } => {
            let card = kurt_kb::card::card(&kb, id).with_context(|| format!("no concept `{id}`"))?;
            println!("{} ({})\n{}", card.concept.name, card.concept.kind.as_str(), card.concept.summary);
            if !card.traits.is_empty() {
                println!("It is: {}", card.traits.iter().map(|t| t.text.as_str()).collect::<Vec<_>>().join(", "));
            }
            let with = |text: &str, cite: &[String]| match cite {
                [] => text.to_string(),
                _ => format!("{text} [{}]", cite.join(", ")),
            };
            for a in &card.aspects {
                println!("\n{}", a.heading);
                for l in &a.lines {
                    println!("  {}", with(&l.text, &l.cite));
                }
                if !a.items.is_empty() {
                    let items: Vec<String> = a.items.iter().map(|i| with(&i.name, &i.cite)).collect();
                    println!("  {}", items.join("; "));
                }
                if let Some(q) = &a.question {
                    println!("  and {} more: kurt ask \"{q}\"", a.more);
                }
            }
        }
    }
    Ok(())
}
