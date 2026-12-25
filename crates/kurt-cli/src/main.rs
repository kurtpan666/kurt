//! `kurt`: the command line of Kurt, a cryptographic research assistant.

mod explain;
mod mcp;
mod show;

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, bail};
use clap::{Parser, Subcommand};
use kurt_kb::KnowledgeBase;
use show::{Page, say};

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
    /// Serve Kurt to an AI agent of your own, such as Claude Code, over the
    /// Model Context Protocol on stdin and stdout. Its tools only read: the
    /// knowledge base, papers on this computer and the library.
    Mcp,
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
    /// Everything known about a concept. Give its name, acronym, symbol or
    /// ID (`895FM5`, `kurt://concept/895FM5`), or its entry in Math 2.0,
    /// Wikidata or the English Wikipedia.
    Concept { id: String },
    /// Fresh concept IDs, never given before.
    Mint {
        /// How many.
        #[arg(default_value_t = 1)]
        count: usize,
        /// For concepts of Kurt's own knowledge base (kb/) rather than of
        /// yours (those begin with 0).
        #[arg(long)]
        kurt: bool,
    },
    /// The ID of every concept, with its symbol, name and entries in other
    /// systems.
    Ids {
        /// As JSON.
        #[arg(long)]
        json: bool,
        /// Instead, check that nothing given in this earlier register
        /// (`kb/ids.toml`) is taken away or moved; fail if something is.
        #[arg(long, value_name = "FILE")]
        kept: Option<PathBuf>,
    },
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
        // The answers go to stdout; for `kurt mcp` nothing else may.
        .with_writer(std::io::stderr)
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
        Command::Mcp => mcp::serve(cli.kb.clone(), data_dir(&cli)),
    }
}

fn ask(cli: &Cli, question: &str, assume: &[String], limit: usize, evidence: bool, json: bool) -> anyhow::Result<()> {
    let kb = load_kb(cli)?;
    let mut o = Page::default();
    let q = show::Question { text: question, assume, limit, evidence, json };
    let done = show::answer(&mut o, &kb, &data_dir(cli).join("corpus.json"), &q);
    o.print();
    done
}

fn export(cli: &Cli, atom: &str, assume: &[String], target: &str, run: bool) -> anyhow::Result<()> {
    let kb = load_kb(cli)?;
    let target: kurt_formal::Target = serde_json::from_value(serde_json::Value::String(target.to_lowercase()))
        .context("target is coq, lean or isabelle")?;
    let hyps = show::assumptions(&kb, assume)?;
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
    let (a, is_tex) = show::read_paper(&kb, paper)?;
    let mut o = Page::default();
    let done = match read {
        Some(name) => show::statement(&mut o, &a, name, json),
        None if json => serde_json::to_string_pretty(&a).map(|text| say!(o, "{text}")).map_err(Into::into),
        None => {
            show::analysis(&mut o, &a, is_tex, "with --read \"Theorem 1\"");
            Ok(())
        }
    };
    o.print();
    done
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
    let mut c = show::library(&path, &kb);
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
            let mut o = Page::default();
            show::found(&mut o, &c.search(Some(&kb), &q), 0);
            o.print();
        }
        CorpusCommand::Show { paper, comments } => {
            let p = c.resolve(paper).with_context(|| format!("no paper `{paper}` in the corpus"))?;
            let mut o = Page::default();
            show::paper_page(&mut o, &c, p);
            if let (true, Some(n)) = (*comments, p.snark_express_id) {
                let f = kurt_corpus::default_fetcher(Duration::from_secs(20));
                let api = kurt_corpus::snarkexpress::api_from_env();
                say!(o);
                show::comments(&mut o, &kurt_corpus::snarkexpress::discussion(f.as_ref(), api.as_deref(), n)?, "");
            }
            o.print();
        }
        CorpusCommand::Cite { paper } => {
            let p = c.resolve(paper).with_context(|| format!("no paper `{paper}` in the corpus"))?;
            println!("{}", kurt_corpus::bibtex::entry(p, &kurt_corpus::bibtex::suggest_key(p, |_| false)));
        }
        CorpusCommand::Open { tag } => {
            let mut o = Page::default();
            show::open_problems(&mut o, &c, tag.as_deref());
            o.print();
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
            let mut o = Page::default();
            let done = show::find_concept(&mut o, &kb, id);
            o.print();
            done?;
        }
        KbCommand::Mint { count, kurt } => {
            let mut minted: Vec<String> = Vec::new();
            for _ in 0..*count {
                let id = kurt_kb::ids::mint(!kurt, |id| kb.uid_taken(id) || minted.iter().any(|m| m == id));
                println!("{id}");
                minted.push(id);
            }
        }
        KbCommand::Ids { kept: Some(file), .. } => {
            let text = std::fs::read_to_string(file).with_context(|| format!("reading {}", file.display()))?;
            let before = kurt_kb::Register::from_toml(&text).map_err(|e| anyhow::anyhow!("{}: {e}", file.display()))?;
            let taken = kb.register().taken_away(&before);
            for t in &taken {
                eprintln!("{t}");
            }
            if !taken.is_empty() {
                bail!(
                    "{} of what the register gave before is taken away or moved: an ID is given once, never \
                     changed and never given again; retire a concept's ID under [[retired]] instead",
                    taken.len()
                );
            }
            println!(
                "All {} IDs given before are still given to the same concepts, and the {} retired are still retired.",
                before.given.len(),
                before.retired.len()
            );
        }
        KbCommand::Ids { json, kept: None } => {
            let mut o = Page::default();
            show::ids(&mut o, &kb, *json)?;
            o.print();
        }
    }
    Ok(())
}
