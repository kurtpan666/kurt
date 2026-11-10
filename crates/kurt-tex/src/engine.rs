//! Compiling LaTeX with whatever engine is installed.
//!
//! `latexmk` is preferred because it runs BibTeX or Biber and repeats passes
//! as needed; Tectonic and the plain engines are fallbacks. Engines run
//! without shell escape, in the directory of the root file, writing to a
//! build directory so that the sources stay clean.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use kurt_formal::run::run_command_env;
use regex::Regex;
use serde::Serialize;

use crate::log::{self, LogSummary};

#[derive(Clone, Debug, Serialize)]
pub struct Engine {
    /// `latexmk`, `tectonic`, `pdflatex`, `xelatex` or `lualatex`.
    pub id: &'static str,
    pub path: PathBuf,
}

const ENGINES: [&str; 5] = ["latexmk", "tectonic", "pdflatex", "xelatex", "lualatex"];

/// Finds `name` on the PATH (or through `KURT_TOOL_<NAME>`).
pub fn which(name: &str) -> Option<PathBuf> {
    let var = format!("KURT_TOOL_{}", name.to_ascii_uppercase().replace('-', "_"));
    if let Some(p) = std::env::var_os(var).map(PathBuf::from)
        && p.is_file()
    {
        return Some(p);
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).find_map(|dir| {
        let p = dir.join(name);
        if p.is_file() {
            return Some(p);
        }
        let exe = dir.join(format!("{name}.exe"));
        exe.is_file().then_some(exe)
    })
}

/// The engines installed on this machine.
pub fn detect() -> Vec<Engine> {
    ENGINES.iter().filter_map(|id| which(id).map(|path| Engine { id, path })).collect()
}

/// The TeX program a document asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Program {
    Pdflatex,
    Xelatex,
    Lualatex,
}

impl Program {
    pub fn as_str(self) -> &'static str {
        match self {
            Program::Pdflatex => "pdflatex",
            Program::Xelatex => "xelatex",
            Program::Lualatex => "lualatex",
        }
    }
}

static MAGIC_PROGRAM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?mi)^%\s*!\s*TEX\s+(?:TS-)?program\s*=\s*(\w+)").expect("valid regex"));
static UNICODE_PACKAGES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^[^%\n]*\\usepackage(?:\[[^\]]*\])?\{[^}]*\b(fontspec|unicode-math|xeCJK|polyglossia|luatexja|luacode|ctex)\b")
        .expect("valid regex")
});

/// Chooses the program from a `% !TEX program = ...` line or from packages
/// that need a Unicode engine.
pub fn program_for(source: &str) -> Program {
    if let Some(c) = MAGIC_PROGRAM.captures(source) {
        match c[1].to_ascii_lowercase().as_str() {
            "xelatex" | "xetex" => return Program::Xelatex,
            "lualatex" | "luatex" => return Program::Lualatex,
            "pdflatex" | "pdftex" | "latex" => return Program::Pdflatex,
            _ => {}
        }
    }
    match UNICODE_PACKAGES.captures(source) {
        Some(c) if c[1].starts_with("lua") => Program::Lualatex,
        Some(_) => Program::Xelatex,
        None => Program::Pdflatex,
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct CompileResult {
    /// A PDF was produced (possibly despite errors).
    pub ok: bool,
    #[serde(skip)]
    pub pdf: Option<PathBuf>,
    pub engine: String,
    pub program: Program,
    pub command: Vec<String>,
    pub duration_ms: u64,
    pub timed_out: bool,
    pub log: LogSummary,
    /// The end of the raw log, for when the diagnostics are not enough.
    pub tail: String,
    pub synctex: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum CompileError {
    #[error("no TeX engine is installed (install TeX Live, MacTeX or Tectonic)")]
    NoEngine,
    #[error("{0}")]
    Io(String),
}

fn io(e: std::io::Error) -> CompileError {
    CompileError::Io(e.to_string())
}

fn tail(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut start = s.len() - max;
    while !s.is_char_boundary(start) {
        start += 1;
    }
    s[start..].to_string()
}

/// Compiles `root` (an absolute path) into `out_dir`.
pub fn compile(root: &Path, out_dir: &Path, timeout: Duration) -> Result<CompileResult, CompileError> {
    let engines = detect();
    if engines.is_empty() {
        return Err(CompileError::NoEngine);
    }
    let dir = root.parent().ok_or_else(|| CompileError::Io("the root file has no directory".into()))?;
    let file = root.file_name().ok_or_else(|| CompileError::Io("not a file".into()))?.to_string_lossy().into_owned();
    let stem = root.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let source = std::fs::read_to_string(root).map_err(io)?;
    let program = program_for(&source);
    std::fs::create_dir_all(out_dir).map_err(io)?;
    let out = out_dir.display().to_string();
    // No wrapping of log lines, so that messages can be read back.
    let env = [("max_print_line", "10000"), ("error_line", "254"), ("half_error_line", "238")];
    let start = Instant::now();
    let find = |id: &str| engines.iter().find(|e| e.id == id);

    let pdf_path = out_dir.join(format!("{stem}.pdf"));
    let before = std::fs::metadata(&pdf_path).and_then(|m| m.modified()).ok();
    let mut timed_out = false;
    let mut console = String::new();
    let (engine, command): (String, Vec<String>) = if let Some(mk) =
        find("latexmk").filter(|_| find(program.as_str()).is_some())
    {
        let mode = match program {
            Program::Pdflatex => "-pdf",
            Program::Xelatex => "-xelatex",
            Program::Lualatex => "-lualatex",
        };
        let args: Vec<String> = [
            mode,
            "-interaction=nonstopmode",
            "-file-line-error",
            "-synctex=1",
            "-f",
            &format!("-outdir={out}"),
            &file,
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let o = run_command_env(&mk.path, &args, Some(dir), timeout, &env).map_err(io)?;
        timed_out = o.timed_out;
        console = format!("{}\n{}", o.stdout, o.stderr);
        ("latexmk".into(), std::iter::once(mk.path.display().to_string()).chain(args).collect())
    } else if let Some(tt) = find("tectonic") {
        let args: Vec<String> = ["-X", "compile", "--synctex", "--keep-logs", "--outdir", &out, &file]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let o = run_command_env(&tt.path, &args, Some(dir), timeout, &env).map_err(io)?;
        timed_out = o.timed_out;
        console = format!("{}\n{}", o.stdout, o.stderr);
        ("tectonic".into(), std::iter::once(tt.path.display().to_string()).chain(args).collect())
    } else {
        let Some(e) = find(program.as_str()).or_else(|| engines.iter().find(|e| e.id.ends_with("latex"))) else {
            return Err(CompileError::NoEngine);
        };
        let args: Vec<String> =
            ["-interaction=nonstopmode", "-file-line-error", "-synctex=1", &format!("-output-directory={out}"), &file]
                .iter()
                .map(|s| s.to_string())
                .collect();
        // Up to three passes; BibTeX after the first when it is called for.
        for pass in 0..3 {
            let left = timeout.saturating_sub(start.elapsed());
            if left.is_zero() {
                timed_out = true;
                break;
            }
            let o = run_command_env(&e.path, &args, Some(dir), left, &env).map_err(io)?;
            timed_out = o.timed_out;
            console = format!("{}\n{}", o.stdout, o.stderr);
            if timed_out {
                break;
            }
            let aux = std::fs::read_to_string(out_dir.join(format!("{stem}.aux"))).unwrap_or_default();
            if pass == 0
                && aux.contains("\\bibdata")
                && let Some(bibtex) = which("bibtex")
            {
                let dir_s = dir.display().to_string();
                let inputs = format!("{dir_s}:");
                let benv = [("BIBINPUTS", inputs.as_str()), ("BSTINPUTS", inputs.as_str())];
                let _ = run_command_env(
                    &bibtex,
                    std::slice::from_ref(&stem),
                    Some(out_dir),
                    Duration::from_secs(30),
                    &benv,
                );
                continue;
            }
            let log_text = std::fs::read_to_string(out_dir.join(format!("{stem}.log"))).unwrap_or_default();
            if !log_text.contains("Rerun to get") && !log_text.contains("undefined references") {
                break;
            }
        }
        (e.id.to_string(), std::iter::once(e.path.display().to_string()).chain(args).collect())
    };

    let log_text = std::fs::read(out_dir.join(format!("{stem}.log")))
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default();
    let mut summary = log::parse(if log_text.is_empty() { &console } else { &log_text });
    if timed_out {
        summary.items.insert(
            0,
            log::LogItem {
                severity: crate::doc::Severity::Error,
                message: format!("The engine did not finish within {} s", timeout.as_secs()),
                file: None,
                line: None,
            },
        );
        summary.errors += 1;
    }
    let after = std::fs::metadata(&pdf_path).and_then(|m| m.modified()).ok();
    let fresh = after.is_some() && (before.is_none() || after > before || summary.errors == 0);
    let synctex =
        out_dir.join(format!("{stem}.synctex.gz")).is_file() || out_dir.join(format!("{stem}.synctex")).is_file();
    if !fresh && summary.items.is_empty() {
        // Nothing parsed, nothing built: surface the console.
        summary.items.push(log::LogItem {
            severity: crate::doc::Severity::Error,
            message: console
                .lines()
                .rev()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("The engine produced no output")
                .to_string(),
            file: None,
            line: None,
        });
        summary.errors += 1;
    }
    Ok(CompileResult {
        ok: fresh,
        pdf: after.is_some().then_some(pdf_path),
        engine,
        program,
        command,
        duration_ms: start.elapsed().as_millis() as u64,
        timed_out,
        tail: tail(if log_text.is_empty() { &console } else { &log_text }, 6000),
        log: summary,
        synctex,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn program_choice() {
        assert_eq!(program_for("\\documentclass{article}"), Program::Pdflatex);
        assert_eq!(program_for("% !TEX program = xelatex\n\\documentclass{article}"), Program::Xelatex);
        assert_eq!(program_for("\\usepackage{fontspec}"), Program::Xelatex);
        assert_eq!(program_for("%\\usepackage{fontspec}\n\\usepackage[a]{amsmath,luacode}"), Program::Lualatex);
        assert_eq!(program_for("% !TeX TS-program = pdflatex\n\\usepackage{fontspec}"), Program::Pdflatex);
    }
}
