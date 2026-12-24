//! `kurt explain`: has Claude explain the main proof of a paper.

use std::io::{IsTerminal, stderr, stdin};
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, bail};
use kurt_engine::explain::{Known, Order, latex, name_for, pdf};
use kurt_engine::workspace::{first_free, turn};
use kurt_kb::KnowledgeBase;
use kurt_oracle::explain::{Check, Explanation, Failure, Level, Paper, Phase, Progress, Wish, estimate};
use kurt_oracle::{Access, Oracle, OracleError};
use tokio::sync::watch;

#[derive(clap::Args, Debug)]
pub struct Options {
    /// A PDF, or the main file of its LaTeX source.
    paper: PathBuf,
    /// For whom: undergraduate, graduate or researcher.
    #[arg(long, default_value = "graduate", value_parser = crate::word::<Level>)]
    level: Level,
    /// What to dwell on, e.g. `"the step from game 3 to game 4"`.
    #[arg(long, default_value = "")]
    focus: String,
    /// The language to write in.
    #[arg(long, default_value = "English")]
    language: String,
    /// Where to write it, if not beside the paper.
    #[arg(long, short)]
    out: Option<PathBuf>,
    /// Send the paper without asking again.
    #[arg(long, short)]
    yes: bool,
}

pub fn run(o: &Options, kb: &KnowledgeBase, data: &Path) -> anyhow::Result<()> {
    let (paper, known) = read(&o.paper, kb)?;
    let out = place(o)?;
    let estimate = estimate(&paper).map_err(anyhow::Error::msg)?;
    let Some(oracle) = Oracle::from_env() else {
        bail!(
            "Kurt has no access to Claude. Sign in with `ant auth login`, or put an API key into ANTHROPIC_API_KEY.\n\
             How to get `ant`: https://platform.claude.com/docs/en/cli-sdks-libraries/cli/quickstart"
        );
    };
    let what = match &paper {
        Paper::Pdf { pages: 1, .. } => "1 page".to_string(),
        Paper::Pdf { pages, .. } => format!("{pages} pages"),
        Paper::Latex(text) => format!("{} characters of LaTeX", text.chars().count()),
    };
    eprintln!("{} ({what}) goes to Anthropic twice: to be explained, and to check the explanation.", o.paper.display());
    let price = match estimate {
        Some(e) => format!("that usually costs about ${:.2}, and at most ${:.2}", e.usual, e.most),
        None => "Kurt does not know what this model costs".to_string(),
    };
    eprintln!("Claude ({}) works on {}; {price}.", oracle.explains(), account(&oracle.access));
    if !o.yes && !agreed()? {
        return Ok(());
    }

    let mut order = Order {
        oracle,
        paper,
        file: way(out.parent().unwrap_or(Path::new("")), &o.paper).to_string_lossy().into_owned(),
        known,
        wish: Wish { level: o.level, focus: o.focus.clone(), language: o.language.clone() },
        most: estimate.map(|e| e.most),
    };
    let runtime = tokio::runtime::Runtime::new()?;
    let (done, document) = loop {
        match runtime.block_on(carry_out(&order)) {
            Ok(done) => break done,
            Err(Failure { why: why @ OracleError::Dearer { most, .. }, .. }) if stdin().is_terminal() => {
                eprintln!("{}", sentence(&why.to_string()));
                if !agreed()? {
                    return Ok(());
                }
                order.most = Some(most);
            }
            Err(e) => match e.bill.dollars {
                Some(d) if d > 0.0 => bail!("{e} (${d:.2} were spent)"),
                _ => bail!("{e}"),
            },
        }
    };

    let written = match turn().write(&out, document.as_bytes()) {
        Ok(_) => out,
        // It was paid for: it goes where Kurt can write in any case.
        Err(e) => {
            let kept = data.join("unsaved").join(out.file_name().unwrap_or_default());
            turn().write(&kept, document.as_bytes()).with_context(|| format!("writing {}: {e}", out.display()))?;
            eprintln!("{} could not be written ({e})", out.display());
            kept
        }
    };
    tell(&done, &order.known.missing(&done.body));
    println!("{}", written.display());
    Ok(())
}

/// The paper as it is sent, and what Kurt knows of it.
fn read(path: &Path, kb: &KnowledgeBase) -> anyhow::Result<(Paper, Known)> {
    if path.extension().is_none_or(|e| e != "tex") {
        let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        let known = Known::of_pdf(kb, &bytes);
        return Ok((pdf(bytes).map_err(anyhow::Error::msg)?, known));
    }
    // Included files are looked up next to the document.
    let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let load = |p: &str| kurt_tex::encoding::read(&dir.join(p)).ok();
    let text = load(&name).with_context(|| format!("reading {}", path.display()))?;
    let doc = kurt_tex::parse(&name, &text, &load);
    let source = kurt_tex::doc::Flat::build(&name, &text, &load).text;
    Ok((latex(&doc, &source), Known::of_tex(kb, &doc, &kurt_paper::paper_id(source.as_bytes()))))
}

/// The file to write: the one that was asked for, or a new one beside the
/// paper. That it can be written should be clear before anything is paid.
fn place(o: &Options) -> anyhow::Result<PathBuf> {
    if let Some(out) = &o.out {
        if out.exists() {
            bail!("{} exists already", out.display());
        }
        let dir = out.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
        if !dir.is_dir() {
            bail!("there is no directory {}", dir.display());
        }
        return Ok(out.clone());
    }
    let name = o.paper.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let free = first_free(&name_for(&name), |n| o.paper.with_file_name(n).exists()).context("no free file name")?;
    Ok(o.paper.with_file_name(free))
}

/// The way from a directory to a file, as a link needs it.
fn way(dir: &Path, file: &Path) -> PathBuf {
    let dir = if dir.as_os_str().is_empty() { Path::new(".") } else { dir };
    let (Ok(dir), Ok(file)) = (dir.canonicalize(), file.canonicalize()) else { return file.to_path_buf() };
    let shared = dir.components().zip(file.components()).take_while(|(a, b)| a == b).count();
    let up = dir.components().skip(shared).map(|_| Component::ParentDir);
    up.chain(file.components().skip(shared)).collect()
}

/// Who pays.
fn account(access: &Access) -> String {
    match access {
        Access::Key => "your key".into(),
        Access::Variable(name) => format!("the account of {name}"),
        Access::Login(name) => format!("the account of your login with `ant` (profile {name})"),
    }
}

fn sentence(s: &str) -> String {
    let mut chars = s.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).chain(['.']).collect()).unwrap_or_default()
}

fn agreed() -> anyhow::Result<bool> {
    if !stdin().is_terminal() {
        bail!("nobody is here to agree to that; with --yes the paper is sent without asking");
    }
    eprint!("Go on? [y/N] ");
    let mut line = String::new();
    stdin().read_line(&mut line)?;
    Ok(matches!(line.trim().to_lowercase().as_str(), "y" | "yes"))
}

/// Has the paper explained, and shows how far that is. ^C ends it, and with
/// it what it costs.
async fn carry_out(order: &Order) -> Result<(Explanation, String), Failure> {
    let (progress, seen) = watch::channel(Progress::default());
    let (stop, stopped) = watch::channel(false);
    let shown = tokio::spawn(show(seen));
    let interrupts = tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            stop.send_replace(true);
            if tokio::signal::ctrl_c().await.is_ok() {
                std::process::exit(130);
            }
        }
    });
    let done = order.carry_out(&progress, stopped).await;
    drop(progress);
    let _ = shown.await;
    interrupts.abort();
    done
}

/// One line that changes, or in a log one line for each step.
async fn show(mut seen: watch::Receiver<Progress>) {
    let live = stderr().is_terminal();
    let mut last = None;
    loop {
        let p = *seen.borrow_and_update();
        let step = match p.phase {
            Phase::Reading => "Claude reads the paper",
            Phase::Writing => "Claude writes the explanation",
            Phase::Checking => "Claude checks the explanation against the paper",
        };
        if live {
            let count = match p.phase {
                Phase::Reading => String::new(),
                Phase::Writing => format!(": {}", counted(p.words, "word")),
                Phase::Checking => format!(": {}", counted(p.corrections, "correction")),
            };
            eprint!("\r\x1b[K{step}{count}");
        } else if last != Some(p.phase) {
            eprintln!("{step}");
        }
        last = Some(p.phase);
        if seen.changed().await.is_err() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    if live {
        eprint!("\r\x1b[K");
    }
}

fn counted(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

fn tell(done: &Explanation, missing: &[String]) {
    let cost = done.bill.dollars.map(|d| format!(", ${d:.2}")).unwrap_or_default();
    eprintln!(
        "{}, {} by the second reading{cost}",
        counted(done.words, "word"),
        counted(done.corrections, "correction")
    );
    if let Some(why) = &done.cut {
        eprintln!("The end of the explanation is missing: {why}.");
    }
    if let Check::Broken(why) | Check::Missing(why) = &done.check {
        eprintln!("It was not checked to the end: {why}.");
    }
    if !missing.is_empty() {
        eprintln!("It names places that Kurt did not find in the paper: {}.", missing.join(", "));
    }
    eprintln!("Nobody has checked it. Where it differs from the paper, trust the paper.");
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_link_leads_from_the_explanation_to_the_paper() {
        let dir = tempfile::tempdir().unwrap();
        let at = |p: &str| dir.path().join(p);
        std::fs::create_dir_all(at("a/papers")).unwrap();
        std::fs::create_dir_all(at("a/notes/new")).unwrap();
        std::fs::write(at("a/papers/x.pdf"), "").unwrap();
        for (from, to) in [("a/papers", "x.pdf"), ("a", "papers/x.pdf"), ("a/notes/new", "../../papers/x.pdf")] {
            assert_eq!(way(&at(from), &at("a/papers/x.pdf")), Path::new(to), "{from}");
        }
    }
}
