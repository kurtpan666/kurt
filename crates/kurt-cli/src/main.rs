//! `kurt`: the command line of Kurt, a cryptographic research assistant.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, bail};
use clap::{Args, Parser, Subcommand};
use kurt_kb::{KnowledgeBase, reason};

#[derive(Parser, Debug)]
#[command(
    name = "kurt",
    version,
    about = "Kurt, a workbench for reading, writing and verifying cryptography papers. Every answer comes with a certificate the kernel has checked.",
    long_about = None,
    args_conflicts_with_subcommands = true
)]
struct Cli {
    /// Extra knowledge-base files to load (a directory of `.kl` and `.toml` files).
    #[arg(long, global = true, env = "KURT_KB")]
    kb: Option<PathBuf>,
    /// Where Kurt keeps builds, caches and the corpus.
    #[arg(long, global = true, env = "KURT_DATA")]
    data_dir: Option<PathBuf>,
    /// A folder or a file to open: `kurt .`, `kurt paper.tex`. Without it,
    /// Kurt opens its own desk folder.
    path: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Open a folder or a file in the interface (the default command).
    Serve(ServeArgs),
    /// Ask a question in English or as a Kurt Logic query.
    Ask {
        question: String,
        /// A hypothesis, e.g. `holds(io)` or `subset(np, bpp)` (repeatable).
        #[arg(long = "assume", short = 'a')]
        assume: Vec<String>,
        #[arg(long, default_value_t = 20)]
        limit: usize,
        /// Print the full JSON response (certificates included).
        #[arg(long)]
        json: bool,
    },
    /// Export the certificate of a derivable atom to a proof assistant.
    Export {
        atom: String,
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
        #[arg(long)]
        json: bool,
    },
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

#[derive(Args, Debug)]
struct ServeArgs {
    /// The folder to work in, or a file to open in its folder.
    path: Option<PathBuf>,
    #[arg(long, default_value = "127.0.0.1:7878", env = "KURT_ADDR")]
    addr: SocketAddr,
    /// Do not open the browser.
    #[arg(long)]
    no_open: bool,
    /// Serve the interface from a directory (for development).
    #[arg(long)]
    web_dir: Option<PathBuf>,
    /// The paper site to sync by default.
    #[arg(long, default_value = kurt_corpus::SNARK_EXPRESS, env = "KURT_CORPUS_URL")]
    corpus_url: String,
    /// The SNARK Express API origin (found from the site when omitted).
    #[arg(long, env = "KURT_SNARK_EXPRESS_API")]
    snark_express_api: Option<String>,
    /// Allow serving on a non-loopback address. The API runs local proof
    /// assistants; only use this on a trusted network.
    #[arg(long)]
    allow_remote: bool,
    /// Network timeout in seconds for corpus syncs and PDF downloads.
    #[arg(long, default_value_t = 30)]
    timeout: u64,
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
        /// The SNARK Express API origin (found from the site when omitted).
        #[arg(long, env = "KURT_SNARK_EXPRESS_API")]
        api: Option<String>,
    },
    /// Search the corpus.
    Search {
        query: String,
        #[arg(long)]
        area: Option<String>,
        #[arg(long)]
        topic: Option<String>,
        #[arg(long, default_value_t = 10)]
        limit: usize,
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

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "kurt=info,kurt_server=info".into()),
        )
        .with_target(false)
        .init();
    let command = match &cli.command {
        Some(c) => c,
        None => {
            // `kurt` and `kurt PATH` are `kurt serve [PATH]`.
            let mut args = vec!["kurt".to_string(), "serve".to_string()];
            args.extend(cli.path.iter().map(|p| p.display().to_string()));
            let again = Cli::parse_from(args);
            let Some(Command::Serve(a)) = &again.command else { bail!("could not start") };
            return serve(&cli, a);
        }
    };
    match command {
        Command::Serve(a) => serve(&cli, a),
        Command::Ask { question, assume, limit, json } => ask(&cli, question, assume, *limit, *json),
        Command::Export { atom, assume, target, run } => export(&cli, atom, assume, target, *run),
        Command::Check { certificate } => check(&cli, certificate),
        Command::Analyze { paper, json } => analyze(&cli, paper, *json),
        Command::Games { file, json, easycrypt, smt } => games(file, *json, *easycrypt, *smt),
        Command::Protocol { file, out, run } => protocol(file, out.as_deref(), *run),
        Command::Tools { json } => tools(*json),
        Command::Corpus { command } => corpus(&cli, command),
        Command::Kb { command } => kb(&cli, command),
    }
}

fn serve(cli: &Cli, a: &ServeArgs) -> anyhow::Result<()> {
    let mut config = kurt_server::Config::new(data_dir(cli));
    // A file opens in its folder.
    let mut open: Option<String> = None;
    if let Some(p) = &a.path {
        let abs = std::path::absolute(p).with_context(|| format!("resolving {}", p.display()))?;
        if abs.is_file() {
            open = abs.file_name().map(|n| n.to_string_lossy().into_owned());
            config.workspace = abs.parent().map(Path::to_path_buf).unwrap_or(abs);
        } else if abs.is_dir() {
            config.workspace = abs;
        } else {
            bail!("{} is neither a folder nor a file", p.display());
        }
    }
    config.addr = a.addr;
    config.web_dir = a.web_dir.clone();
    config.corpus_url = a.corpus_url.clone();
    config.snark_express_api = a.snark_express_api.clone();
    config.kb_extra = cli.kb.clone();
    config.allow_remote = a.allow_remote;
    config.fetch_timeout = Duration::from_secs(a.timeout.max(1));
    let state = kurt_server::load_state(config)?;
    let url = match &open {
        Some(file) => format!("http://{}/#/open/{}", a.addr, file.replace(' ', "%20")),
        None => format!("http://{}", a.addr),
    };
    println!(
        "Kurt {}: {} concepts, {} facts, {} rules (theory {}).",
        env!("CARGO_PKG_VERSION"),
        state.kb.concepts().len(),
        state.kb.theory().facts().len(),
        state.kb.theory().rules().len(),
        &state.kb.theory().digest()[..16]
    );
    println!("Workspace: {}", state.workspace.root().display());
    println!("Open {url}");
    if !a.no_open && std::io::IsTerminal::is_terminal(&std::io::stdout()) {
        open_browser(&url);
    }
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    rt.block_on(kurt_server::serve(state))
}

/// Best effort: a failure only means the user opens the address by hand.
fn open_browser(url: &str) {
    let (program, args): (&str, Vec<&str>) = if cfg!(target_os = "macos") {
        ("open", vec![url])
    } else if cfg!(target_os = "windows") {
        ("cmd", vec!["/C", "start", "", url])
    } else {
        ("xdg-open", vec![url])
    };
    let _ = std::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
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

fn ask(cli: &Cli, question: &str, assume: &[String], limit: usize, json: bool) -> anyhow::Result<()> {
    let kb = load_kb(cli)?;
    let interp = kurt_kb::nl::interpret(&kb, question);
    let Some(query) = interp.query.clone() else {
        bail!("could not read the question ({}); try a Kurt Logic query such as `implies(owf, X)`", interp.reading);
    };
    let mut hyps = assume.to_vec();
    hyps.extend(interp.hypotheses.iter().cloned());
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
    if r.answers.is_empty() {
        println!("\nNo derivation.");
        if let Some(w) = &r.why_not {
            println!("{}", serde_json::to_string_pretty(w)?);
        }
        return Ok(());
    }
    println!();
    for (i, a) in r.answers.iter().enumerate() {
        let b: Vec<String> = a.bindings.iter().map(|(v, b)| format!("{v} = {}", b.label)).collect();
        println!("{}. {}", i + 1, if b.is_empty() { "yes".to_string() } else { b.join(", ") });
        for p in &a.proofs {
            print_proof(p, "   ");
        }
    }
    if r.truncated {
        println!("(more answers exist; raise --limit)");
    }
    Ok(())
}

fn export(cli: &Cli, atom: &str, assume: &[String], target: &str, run: bool) -> anyhow::Result<()> {
    let kb = load_kb(cli)?;
    let target: kurt_formal::Target = serde_json::from_value(serde_json::Value::String(target.to_lowercase()))
        .context("target is coq, lean or isabelle")?;
    let hyps = reason::parse_hypotheses(assume)?;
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

fn analyze(cli: &Cli, paper: &Path, json: bool) -> anyhow::Result<()> {
    let kb = load_kb(cli)?;
    let is_tex = paper.extension().is_some_and(|e| e == "tex");
    let a = if is_tex {
        // Included files are looked up next to the document.
        let dir = paper.parent().map(Path::to_path_buf).unwrap_or_default();
        let name = paper.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let load = |p: &str| std::fs::read_to_string(dir.join(p)).ok();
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
        println!("  {} ({place}){}", e.heading, if e.element.proof.is_some() { "" } else { "  [no proof found]" });
    }
    println!("\nConcepts:");
    for c in a.concepts.iter().take(25) {
        println!("  {} ({}) x{}", c.name, c.kind.as_str(), c.count);
    }
    if !a.claims.is_empty() {
        println!("\nClaims checked against the knowledge base:");
        for c in &a.claims {
            for k in &c.checks {
                println!("  {}: {} -> {}: {:?}. {}", c.claim.element, k.source, k.target, k.status, k.note);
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
        println!("  {}", serde_json::to_string(&r.negligibility)?);
        if let Some(c) = &r.claim {
            println!("  claim: {}", serde_json::to_string(c)?);
        }
        if let Some(c) = &r.concrete {
            println!("  concrete security: {:.1} bits", c.security_bits);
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
    let mut c = kurt_corpus::Corpus::open(&path, &kb)?;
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
            let stats = c.merge(s.papers.clone());
            c.annotate(&kb);
            c.save(&path)?;
            println!("{}", s.summary());
            println!("{} added, {} updated; the corpus has {} papers", stats.added, stats.updated, c.len());
        }
        CorpusCommand::Search { query, area, topic, limit } => {
            let q = kurt_corpus::SearchQuery {
                q: query.clone(),
                area: area.clone(),
                topic: topic.clone(),
                limit: Some(*limit),
                ..Default::default()
            };
            let r = c.search(Some(&kb), &q);
            println!("{} results", r.total);
            for h in r.hits {
                let p = &h.paper;
                println!(
                    "{:7.2}  {} ({})\n         {}\n         {}",
                    h.score,
                    p.title,
                    p.date.as_deref().unwrap_or("?"),
                    p.authors.join(", "),
                    p.url.as_deref().unwrap_or(&p.id)
                );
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
            let card = kurt_kb::maps::concept_card(&kb, id).with_context(|| format!("no concept `{id}`"))?;
            println!("{} ({})\n{}\n", card.concept.name, card.concept.kind.as_str(), card.concept.summary);
            for (pred, facts) in &card.facts {
                println!("{pred}:");
                for f in facts {
                    println!("  {}{}", f.text, if f.direct { "" } else { "  (derived)" });
                }
            }
        }
    }
    Ok(())
}
