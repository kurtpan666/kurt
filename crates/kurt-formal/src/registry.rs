//! The registry of formal verification tools Kurt knows how to drive.
//!
//! Every tool is described declaratively: how to find it, how to ask for its
//! version, how to check a file, how to read its output, and which of Kurt's
//! artefacts can be exported to it. A binary can be overridden with the
//! environment variable `KURT_TOOL_<ID>` (e.g. `KURT_TOOL_PROVERIF`).

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;

use crate::parsers::ParserKind;
use crate::run::run_command;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    /// Game-based computational security proofs.
    Computational,
    /// Symbolic (Dolev-Yao) protocol analysis.
    Symbolic,
    /// Computationally sound protocol provers.
    ComputationalProtocol,
    /// General proof assistants.
    ProofAssistant,
    /// Cryptography libraries on top of a proof assistant.
    Library,
    /// SMT solvers.
    Smt,
    /// Verified implementations and low-level code.
    Implementation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Export {
    /// Kurt Logic certificates (as a second, independent kernel check).
    Certificate,
    /// Game-hopping proof skeletons.
    Games,
    /// Alice-Bob protocol models.
    Protocol,
    /// Bound checks.
    Bounds,
    /// A starter template only.
    Template,
}

/// How a library hosted by another tool is detected.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LibraryProbe {
    /// A directory under `coqc -where`/user-contrib.
    CoqUserContrib { dir: &'static str },
    /// A directory under `$KURT_AFP_DIR/thys`.
    IsabelleAfp { dir: &'static str },
    /// A package name in `$KURT_LEAN_PROJECT/lake-manifest.json`.
    LeanPackage { name: &'static str },
}

#[derive(Clone, Debug, Serialize)]
pub struct Tool {
    pub id: &'static str,
    pub name: &'static str,
    pub category: Category,
    pub description: &'static str,
    pub homepage: &'static str,
    pub binaries: &'static [&'static str],
    pub version_args: &'static [&'static str],
    pub extension: &'static str,
    /// Arguments for checking a file; `{file}`, `{dir}` and `{stem}` are
    /// substituted. Empty when Kurt cannot run the tool directly.
    pub run_args: &'static [&'static str],
    pub parser: ParserKind,
    pub install: &'static str,
    pub exports: &'static [Export],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub library: Option<LibraryProbe>,
    /// The tool hosting a library (e.g. `coq` for SSProve).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host: Option<&'static str>,
    /// Knowledge-base concept for this tool, if any.
    pub concept: &'static str,
}

pub static TOOLS: &[Tool] = &[
    Tool {
        id: "easycrypt",
        name: "EasyCrypt",
        category: Category::Computational,
        description: "Interactive prover for game-based proofs in probabilistic relational Hoare logic; Kurt exports game-hopping skeletons with one lemma per hop.",
        homepage: "https://github.com/EasyCrypt/easycrypt",
        binaries: &["easycrypt"],
        version_args: &["config"],
        extension: "ec",
        run_args: &["compile", "-no-eco", "{file}"],
        parser: ParserKind::EasyCrypt,
        install: "opam pin add -n easycrypt https://github.com/EasyCrypt/easycrypt.git && opam install easycrypt; then `easycrypt why3config` with Alt-Ergo/Z3/CVC5 installed.",
        exports: &[Export::Games],
        library: None,
        host: None,
        concept: "easycrypt",
    },
    Tool {
        id: "cryptoverif",
        name: "CryptoVerif",
        category: Category::ComputationalProtocol,
        description: "Mechanised computational prover for protocols by game transformations, producing concrete bounds.",
        homepage: "https://bblanche.gitlabpages.inria.fr/CryptoVerif/",
        binaries: &["cryptoverif"],
        version_args: &["-help"],
        extension: "ocv",
        run_args: &["{file}"],
        parser: ParserKind::CryptoVerif,
        install: "opam install cryptoverif (or build from the Inria sources).",
        exports: &[Export::Template],
        library: None,
        host: None,
        concept: "cryptoverif",
    },
    Tool {
        id: "proverif",
        name: "ProVerif",
        category: Category::Symbolic,
        description: "Automatic symbolic verifier for the applied pi calculus (secrecy, authentication, equivalence) with unbounded sessions; Kurt compiles Alice-Bob protocols to it.",
        homepage: "https://bblanche.gitlabpages.inria.fr/proverif/",
        binaries: &["proverif"],
        version_args: &["-help"],
        extension: "pv",
        run_args: &["{file}"],
        parser: ParserKind::ProVerif,
        install: "opam install proverif",
        exports: &[Export::Protocol],
        library: None,
        host: None,
        concept: "proverif",
    },
    Tool {
        id: "tamarin",
        name: "Tamarin prover",
        category: Category::Symbolic,
        description: "Symbolic verifier based on multiset rewriting with first-order trace lemmas and native Diffie-Hellman; Kurt compiles Alice-Bob protocols to it.",
        homepage: "https://tamarin-prover.com",
        binaries: &["tamarin-prover"],
        version_args: &["--version"],
        extension: "spthy",
        run_args: &["--prove", "{file}"],
        parser: ParserKind::Tamarin,
        install: "brew install tamarin-prover/tap/tamarin-prover, or a release binary plus Maude 3.x.",
        exports: &[Export::Protocol],
        library: None,
        host: None,
        concept: "tamarin",
    },
    Tool {
        id: "verifpal",
        name: "Verifpal",
        category: Category::Symbolic,
        description: "Symbolic protocol analyser with an Alice-and-Bob style language; Kurt compiles Alice-Bob protocols to it.",
        homepage: "https://verifpal.com",
        binaries: &["verifpal"],
        version_args: &["--version"],
        extension: "vp",
        run_args: &["verify", "{file}"],
        parser: ParserKind::Verifpal,
        install: "go install verifpal.com/cmd/verifpal@latest",
        exports: &[Export::Protocol],
        library: None,
        host: None,
        concept: "verifpal",
    },
    Tool {
        id: "squirrel",
        name: "Squirrel",
        category: Category::ComputationalProtocol,
        description: "Interactive prover in the computationally complete symbolic attacker logic, giving computational guarantees for protocols.",
        homepage: "https://squirrel-prover.github.io",
        binaries: &["squirrel"],
        version_args: &["--version"],
        extension: "sp",
        run_args: &["{file}"],
        parser: ParserKind::Squirrel,
        install: "Build from https://github.com/squirrel-prover/squirrel-prover (opam).",
        exports: &[Export::Template],
        library: None,
        host: None,
        concept: "squirrel",
    },
    Tool {
        id: "deepsec",
        name: "DEEPSEC",
        category: Category::Symbolic,
        description: "Decision procedure for trace equivalence of bounded processes (privacy, unlinkability).",
        homepage: "https://deepsec-prover.github.io",
        binaries: &["deepsec"],
        version_args: &["--help"],
        extension: "dps",
        run_args: &["{file}"],
        parser: ParserKind::DeepSec,
        install: "opam install deepsec",
        exports: &[Export::Template],
        library: None,
        host: None,
        concept: "deepsec",
    },
    Tool {
        id: "coq",
        name: "Coq / Rocq",
        category: Category::ProofAssistant,
        description: "Proof assistant (calculus of inductive constructions). Kurt exports its certificates as Coq developments, giving a second, independent kernel check.",
        homepage: "https://rocq-prover.org",
        binaries: &["coqc", "rocq"],
        version_args: &["--version"],
        extension: "v",
        run_args: &["{file}"],
        parser: ParserKind::Coq,
        install: "opam install coq (or the Rocq Platform); apt install coq on Debian/Ubuntu.",
        exports: &[Export::Certificate, Export::Template],
        library: None,
        host: None,
        concept: "coq",
    },
    Tool {
        id: "lean",
        name: "Lean 4",
        category: Category::ProofAssistant,
        description: "Proof assistant and language with Mathlib. Kurt exports certificates as self-contained Lean 4 files.",
        homepage: "https://lean-lang.org",
        binaries: &["lean"],
        version_args: &["--version"],
        extension: "lean",
        run_args: &["{file}"],
        parser: ParserKind::Lean,
        install: "curl https://raw.githubusercontent.com/leanprover/elan/master/elan-init.sh -sSf | sh",
        exports: &[Export::Certificate, Export::Template],
        library: None,
        host: None,
        concept: "lean",
    },
    Tool {
        id: "isabelle",
        name: "Isabelle/HOL",
        category: Category::ProofAssistant,
        description: "Proof assistant for higher-order logic, hosting CryptHOL and the Archive of Formal Proofs. Kurt exports certificates as Isabelle theories.",
        homepage: "https://isabelle.in.tum.de",
        binaries: &["isabelle"],
        version_args: &["version"],
        extension: "thy",
        run_args: &["build", "-D", "{dir}"],
        parser: ParserKind::Isabelle,
        install: "Download the Isabelle bundle from isabelle.in.tum.de and add bin/ to PATH.",
        exports: &[Export::Certificate, Export::Template],
        library: None,
        host: None,
        concept: "isabelle",
    },
    Tool {
        id: "fstar",
        name: "F*",
        category: Category::Implementation,
        description: "Proof-oriented language with SMT-backed verification, used for HACL* and EverCrypt.",
        homepage: "https://fstar-lang.org",
        binaries: &["fstar.exe", "fstar"],
        version_args: &["--version"],
        extension: "fst",
        run_args: &["{file}"],
        parser: ParserKind::FStar,
        install: "opam install fstar, or a binary release from GitHub.",
        exports: &[Export::Template],
        library: None,
        host: None,
        concept: "fstar",
    },
    Tool {
        id: "z3",
        name: "Z3",
        category: Category::Smt,
        description: "SMT solver. Kurt sends it the negation of a claimed bound: unsat means the claim dominates the derived bound.",
        homepage: "https://github.com/Z3Prover/z3",
        binaries: &["z3"],
        version_args: &["--version"],
        extension: "smt2",
        run_args: &["-smt2", "{file}"],
        parser: ParserKind::Smt,
        install: "apt install z3, brew install z3, or pip install z3-solver.",
        exports: &[Export::Bounds],
        library: None,
        host: None,
        concept: "smt",
    },
    Tool {
        id: "cvc5",
        name: "cvc5",
        category: Category::Smt,
        description: "SMT solver; an independent second opinion on Kurt's bound checks.",
        homepage: "https://cvc5.github.io",
        binaries: &["cvc5"],
        version_args: &["--version"],
        extension: "smt2",
        run_args: &["--lang", "smt2", "{file}"],
        parser: ParserKind::Smt,
        install: "apt install cvc5, or a release binary from GitHub.",
        exports: &[Export::Bounds],
        library: None,
        host: None,
        concept: "smt",
    },
    Tool {
        id: "verus",
        name: "Verus",
        category: Category::Implementation,
        description: "Verification of Rust code with SMT-backed specifications.",
        homepage: "https://github.com/verus-lang/verus",
        binaries: &["verus"],
        version_args: &["--version"],
        extension: "rs",
        run_args: &["{file}"],
        parser: ParserKind::Verus,
        install: "Release binaries at https://github.com/verus-lang/verus/releases.",
        exports: &[Export::Template],
        library: None,
        host: None,
        concept: "fstar",
    },
    Tool {
        id: "hax",
        name: "hax",
        category: Category::Implementation,
        description: "Extracts Rust (e.g. libcrux) to F*, Coq/Rocq and ProVerif models for verification.",
        homepage: "https://github.com/cryspen/hax",
        binaries: &["cargo-hax"],
        version_args: &["--version"],
        extension: "rs",
        run_args: &[],
        parser: ParserKind::ExitCode,
        install: "See https://github.com/cryspen/hax (nix or the setup script).",
        exports: &[],
        library: None,
        host: None,
        concept: "fstar",
    },
    Tool {
        id: "jasmin",
        name: "Jasmin",
        category: Category::Implementation,
        description: "Language for high-assurance, high-speed cryptographic code with extraction to EasyCrypt (libjade, formosa-crypto).",
        homepage: "https://github.com/jasmin-lang/jasmin",
        binaries: &["jasminc"],
        version_args: &["-version"],
        extension: "jazz",
        run_args: &["{file}"],
        parser: ParserKind::ExitCode,
        install: "opam install jasmin",
        exports: &[],
        library: None,
        host: None,
        concept: "easycrypt",
    },
    Tool {
        id: "maude",
        name: "Maude / Maude-NPA",
        category: Category::Symbolic,
        description: "Rewriting logic engine; Maude-NPA performs symbolic protocol analysis modulo equational theories (also the backend of Tamarin).",
        homepage: "https://maude.cs.illinois.edu",
        binaries: &["maude"],
        version_args: &["--version"],
        extension: "maude",
        run_args: &["-no-banner", "-batch", "{file}"],
        parser: ParserKind::ExitCode,
        install: "apt install maude",
        exports: &[],
        library: None,
        host: None,
        concept: "tamarin",
    },
    Tool {
        id: "ssprove",
        name: "SSProve",
        category: Category::Library,
        description: "Coq framework for modular game-based proofs in the style of state-separating proofs.",
        homepage: "https://github.com/SSProve/ssprove",
        binaries: &[],
        version_args: &[],
        extension: "v",
        run_args: &[],
        parser: ParserKind::Coq,
        install: "opam install coq-ssprove",
        exports: &[],
        library: Some(LibraryProbe::CoqUserContrib { dir: "SSProve" }),
        host: Some("coq"),
        concept: "ssprove",
    },
    Tool {
        id: "fcf",
        name: "Foundational Cryptography Framework",
        category: Category::Library,
        description: "Coq library for game-based cryptographic proofs.",
        homepage: "https://github.com/adampetcher/fcf",
        binaries: &[],
        version_args: &[],
        extension: "v",
        run_args: &[],
        parser: ParserKind::Coq,
        install: "Build from https://github.com/adampetcher/fcf with a compatible Coq.",
        exports: &[],
        library: Some(LibraryProbe::CoqUserContrib { dir: "FCF" }),
        host: Some("coq"),
        concept: "fcf",
    },
    Tool {
        id: "cryptohol",
        name: "CryptHOL",
        category: Category::Library,
        description: "Isabelle/HOL (AFP) framework for game-based proofs with probabilistic functions and oracles.",
        homepage: "https://www.isa-afp.org/entries/CryptHOL.html",
        binaries: &[],
        version_args: &[],
        extension: "thy",
        run_args: &[],
        parser: ParserKind::Isabelle,
        install: "Install the Archive of Formal Proofs and set KURT_AFP_DIR to it.",
        exports: &[],
        library: Some(LibraryProbe::IsabelleAfp { dir: "CryptHOL" }),
        host: Some("isabelle"),
        concept: "cryptohol",
    },
    Tool {
        id: "vcvio",
        name: "VCV-io",
        category: Category::Library,
        description: "Lean 4 library for oracle computations and cryptographic reductions.",
        homepage: "https://github.com/dtumad/VCV-io",
        binaries: &[],
        version_args: &[],
        extension: "lean",
        run_args: &[],
        parser: ParserKind::Lean,
        install: "Add VCVio as a dependency of a Lake project and set KURT_LEAN_PROJECT to it.",
        exports: &[],
        library: Some(LibraryProbe::LeanPackage { name: "VCVio" }),
        host: Some("lean"),
        concept: "lean",
    },
    Tool {
        id: "arklib",
        name: "ArkLib",
        category: Category::Library,
        description: "Lean 4 library formalising interactive oracle proofs and SNARK components (e.g. sum-check).",
        homepage: "https://github.com/Verified-zkEVM/ArkLib",
        binaries: &[],
        version_args: &[],
        extension: "lean",
        run_args: &[],
        parser: ParserKind::Lean,
        install: "Add ArkLib as a dependency of a Lake project and set KURT_LEAN_PROJECT to it.",
        exports: &[],
        library: Some(LibraryProbe::LeanPackage { name: "ArkLib" }),
        host: Some("lean"),
        concept: "lean",
    },
];

pub fn tool(id: &str) -> Option<&'static Tool> {
    TOOLS.iter().find(|t| t.id == id)
}

#[derive(Clone, Debug, Serialize)]
pub struct ToolStatus {
    pub id: String,
    pub available: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

pub fn which(bin: &str) -> Option<PathBuf> {
    let p = Path::new(bin);
    if p.is_absolute() {
        return p.is_file().then(|| p.to_path_buf());
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|d| d.join(bin)).find(|c| c.is_file())
}

/// The binary Kurt would use for `tool`, honouring `KURT_TOOL_<ID>`.
pub fn binary(tool: &Tool) -> Option<PathBuf> {
    let var = format!("KURT_TOOL_{}", tool.id.to_ascii_uppercase());
    if let Some(v) = std::env::var_os(&var) {
        let p = PathBuf::from(v);
        if p.is_file() {
            return Some(p);
        }
    }
    let found = tool.binaries.iter().find_map(|b| which(b))?;
    if tool.id == "lean" {
        return Some(elan_toolchain(&found).unwrap_or(found));
    }
    Some(found)
}

/// elan's `lean` is a proxy that, when the default toolchain is a channel
/// such as `stable`, asks the network for the latest release before every
/// run; offline or behind a slow network that takes minutes. Kurt runs
/// files in a fresh directory, where no `lean-toolchain` file applies, so it
/// calls the default toolchain's binary directly: the one named in elan's
/// settings, or for a channel the newest release installed.
fn elan_toolchain(proxy: &Path) -> Option<PathBuf> {
    let bin = proxy.parent()?;
    if !bin.join("elan").is_file() {
        return None;
    }
    let home = bin.parent()?;
    let toolchains = home.join("toolchains");
    let settings = std::fs::read_to_string(home.join("settings.toml")).ok().unwrap_or_default();
    let default = settings
        .lines()
        .find_map(|l| l.trim().strip_prefix("default_toolchain"))
        .map(|v| v.trim_start().trim_start_matches('=').trim().trim_matches('"').to_string());
    let dir_name = |t: &str| t.replace(':', "---").replace('/', "--");
    if let Some(d) = &default
        && d.rsplit(':').next().is_some_and(|v| v.starts_with('v') && v[1..].starts_with(|c: char| c.is_ascii_digit()))
    {
        let p = toolchains.join(dir_name(d)).join("bin").join("lean");
        if p.is_file() {
            return Some(p);
        }
    }
    // A channel: the newest stable release installed.
    let version = |name: &str| -> Option<Vec<u32>> {
        let v = name.strip_prefix("leanprover--lean4---v")?;
        v.split('.').map(|x| x.parse().ok()).collect()
    };
    std::fs::read_dir(&toolchains)
        .ok()?
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let v = version(&name)?;
            let p = e.path().join("bin").join("lean");
            p.is_file().then_some((v, p))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, p)| p)
}

/// Detects a tool and its version.
pub fn detect(tool: &Tool) -> ToolStatus {
    if let Some(probe) = tool.library {
        return detect_library(tool, probe);
    }
    let Some(path) = binary(tool) else {
        return ToolStatus { id: tool.id.into(), available: false, path: None, version: None, note: None };
    };
    let version = if tool.version_args.is_empty() {
        None
    } else {
        let args: Vec<String> = tool.version_args.iter().map(|s| s.to_string()).collect();
        run_command(&path, &args, None, Duration::from_secs(8)).ok().and_then(|o| {
            o.stdout
                .lines()
                .chain(o.stderr.lines())
                .map(str::trim)
                .find(|l| !l.is_empty())
                .map(|l| l.chars().take(120).collect())
        })
    };
    ToolStatus { id: tool.id.into(), available: true, path: Some(path.display().to_string()), version, note: None }
}

fn detect_library(tool: &Tool, probe: LibraryProbe) -> ToolStatus {
    let missing = |note: &str| ToolStatus {
        id: tool.id.into(),
        available: false,
        path: None,
        version: None,
        note: Some(note.to_string()),
    };
    match probe {
        LibraryProbe::CoqUserContrib { dir } => {
            let Some(coq) = tool.host.and_then(self::tool).and_then(binary) else {
                return missing("Coq is not installed");
            };
            let Ok(out) = run_command(&coq, &["-where".to_string()], None, Duration::from_secs(8)) else {
                return missing("`coqc -where` failed");
            };
            let root = PathBuf::from(out.stdout.trim()).join("user-contrib").join(dir);
            if root.is_dir() {
                ToolStatus {
                    id: tool.id.into(),
                    available: true,
                    path: Some(root.display().to_string()),
                    version: None,
                    note: None,
                }
            } else {
                missing(&format!("{} not found", root.display()))
            }
        }
        LibraryProbe::IsabelleAfp { dir } => match std::env::var_os("KURT_AFP_DIR") {
            Some(afp) => {
                let p = PathBuf::from(afp).join("thys").join(dir);
                if p.is_dir() {
                    ToolStatus {
                        id: tool.id.into(),
                        available: true,
                        path: Some(p.display().to_string()),
                        version: None,
                        note: None,
                    }
                } else {
                    missing(&format!("{} not found", p.display()))
                }
            }
            None => missing("set KURT_AFP_DIR to an Archive of Formal Proofs checkout"),
        },
        LibraryProbe::LeanPackage { name } => match std::env::var_os("KURT_LEAN_PROJECT") {
            Some(proj) => {
                let manifest = PathBuf::from(proj).join("lake-manifest.json");
                match std::fs::read_to_string(&manifest) {
                    Ok(text) if text.contains(&format!("\"{name}\"")) || text.contains(name) => ToolStatus {
                        id: tool.id.into(),
                        available: true,
                        path: Some(manifest.display().to_string()),
                        version: None,
                        note: None,
                    },
                    Ok(_) => missing(&format!("{name} is not a dependency in {}", manifest.display())),
                    Err(_) => missing(&format!("cannot read {}", manifest.display())),
                }
            }
            None => missing("set KURT_LEAN_PROJECT to a Lake project that depends on the library"),
        },
    }
}

pub fn detect_all() -> Vec<ToolStatus> {
    TOOLS.iter().map(detect).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elan_proxy_resolves_to_a_toolchain() {
        let home = tempfile::tempdir().unwrap();
        let touch = |rel: &str| {
            let p = home.path().join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, "").unwrap();
            p
        };
        let proxy = touch("bin/lean");
        touch("bin/elan");
        touch("toolchains/leanprover--lean4---v4.9.0/bin/lean");
        let newest = touch("toolchains/leanprover--lean4---v4.36.0/bin/lean");
        touch("toolchains/leanprover--lean4---v4.35.tmp/bin/lean");
        // A channel: the newest release installed, not a half-installed one.
        std::fs::write(home.path().join("settings.toml"), "default_toolchain = \"leanprover/lean4:stable\"\n").unwrap();
        assert_eq!(elan_toolchain(&proxy), Some(newest));
        // A pinned default is used as it is.
        std::fs::write(home.path().join("settings.toml"), "default_toolchain = \"leanprover/lean4:v4.9.0\"\n").unwrap();
        assert_eq!(elan_toolchain(&proxy), Some(home.path().join("toolchains/leanprover--lean4---v4.9.0/bin/lean")));
        // Not elan: left alone.
        assert_eq!(elan_toolchain(&touch("other/lean")), None);
    }

    #[test]
    fn registry_is_well_formed() {
        let mut ids: Vec<&str> = TOOLS.iter().map(|t| t.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), TOOLS.len(), "duplicate tool ids");
        for t in TOOLS {
            assert!(t.library.is_some() || !t.binaries.is_empty(), "{} has no binary", t.id);
            if let Some(h) = t.host {
                assert!(tool(h).is_some(), "{} has unknown host {h}", t.id);
            }
            if !t.run_args.is_empty() {
                assert!(t.run_args.iter().any(|a| a.contains("{file}") || a.contains("{dir}")), "{}", t.id);
            }
        }
    }
}
