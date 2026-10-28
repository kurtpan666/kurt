//! # kurt-formal
//!
//! Kurt's bridge to the formal verification ecosystem:
//!
//! * a registry of tools (EasyCrypt, CryptoVerif, ProVerif, Tamarin, Squirrel,
//!   DEEPSEC, Verifpal, Coq/Rocq, Lean 4, Isabelle/HOL, F*, Z3, cvc5, Verus,
//!   hax, Jasmin, Maude, and the libraries SSProve, FCF, CryptHOL, VCV-io,
//!   ArkLib) with detection and version probing;
//! * a runner with timeouts and output parsers that turn each tool's output
//!   into a uniform verdict;
//! * export of Kurt's certificates to Coq, Lean 4 and Isabelle/HOL, so that a
//!   second, independent kernel re-checks Kurt's derivations;
//! * an Alice-and-Bob protocol language compiled to ProVerif, Tamarin and
//!   Verifpal models.

pub mod certexport;
pub mod parsers;
pub mod protocol;
pub mod proverif;
pub mod registry;
pub mod run;
pub mod tamarin;
pub mod templates;
pub mod verifpal;

use std::path::PathBuf;
use std::time::Duration;

use serde::Serialize;

pub use certexport::{ExportError, Target, export as export_certificate};
pub use parsers::{Item, ItemStatus, ParserKind, Verdict, parse as parse_output};
pub use registry::{Category, Export, TOOLS, Tool, ToolStatus, detect, detect_all, tool};

#[derive(Clone, Debug, Serialize)]
pub struct RunResult {
    pub tool: String,
    pub command: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub duration_ms: u64,
    pub verdict: Verdict,
    pub items: Vec<Item>,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Debug, thiserror::Error)]
pub enum RunError {
    #[error("unknown tool `{0}`")]
    UnknownTool(String),
    #[error("{0} is not installed (install: {1})")]
    NotInstalled(String, String),
    #[error("{0} cannot be run directly by Kurt")]
    NotRunnable(String),
    #[error("{0}")]
    Io(String),
}

/// Writes `files` to a fresh directory and checks `main` with `tool_id`.
pub fn run_tool(
    tool_id: &str,
    files: &[(String, String)],
    main: &str,
    timeout: Duration,
) -> Result<RunResult, RunError> {
    let tool = registry::tool(tool_id).ok_or_else(|| RunError::UnknownTool(tool_id.into()))?;
    if tool.run_args.is_empty() {
        return Err(RunError::NotRunnable(tool.name.into()));
    }
    let bin = registry::binary(tool).ok_or_else(|| RunError::NotInstalled(tool.name.into(), tool.install.into()))?;
    let dir = tempfile::Builder::new().prefix("kurt-").tempdir().map_err(|e| RunError::Io(e.to_string()))?;
    let mut files: Vec<(String, String)> = files.to_vec();
    // `isabelle build -D` needs a ROOT file describing the session.
    if tool.id == "isabelle" && !files.iter().any(|(n, _)| n == "ROOT") {
        let theory = main.trim_end_matches(".thy");
        files.push(("ROOT".into(), format!("session {theory} = HOL +\n  theories {theory}\n")));
    }
    for (name, content) in &files {
        let safe: PathBuf = PathBuf::from(name)
            .file_name()
            .map(PathBuf::from)
            .ok_or_else(|| RunError::Io(format!("bad file name {name}")))?;
        std::fs::write(dir.path().join(safe), content).map_err(|e| RunError::Io(e.to_string()))?;
    }
    let main_path = dir.path().join(main);
    let stem = main_path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let args: Vec<String> = tool
        .run_args
        .iter()
        .map(|a| {
            a.replace("{file}", &main_path.display().to_string())
                .replace("{dir}", &dir.path().display().to_string())
                .replace("{stem}", &stem)
        })
        .collect();
    let out = run::run_command(&bin, &args, Some(dir.path()), timeout).map_err(|e| RunError::Io(e.to_string()))?;
    let (mut verdict, items) = parsers::parse(tool.parser, out.exit_code, &out.stdout, &out.stderr);
    if out.timed_out {
        verdict = Verdict::Error;
    }
    let mut command = vec![bin.display().to_string()];
    command.extend(args);
    Ok(RunResult {
        tool: tool.id.into(),
        command,
        exit_code: out.exit_code,
        timed_out: out.timed_out,
        duration_ms: out.duration.as_millis() as u64,
        verdict,
        items,
        stdout: out.stdout,
        stderr: out.stderr,
    })
}

/// All models Kurt generates for a protocol description.
#[derive(Clone, Debug, Serialize)]
pub struct ProtocolModels {
    pub name: String,
    pub roles: Vec<protocol::RoleScript>,
    pub proverif: String,
    pub tamarin: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verifpal: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verifpal_error: Option<String>,
}

pub fn compile_protocol(src: &str) -> Result<ProtocolModels, protocol::ProtocolError> {
    let p = protocol::parse(src)?;
    let c = protocol::compile(&p)?;
    let (verifpal, verifpal_error) = match verifpal::render(&c) {
        Ok(v) => (Some(v), None),
        Err(e) => (None, Some(e)),
    };
    Ok(ProtocolModels {
        name: p.name.clone(),
        proverif: proverif::render(&c),
        tamarin: tamarin::render(&c),
        verifpal,
        verifpal_error,
        roles: c.roles,
    })
}
