//! # kurt-tex
//!
//! LaTeX for Kurt. A tolerant reader turns a document (and what it
//! `\input`s) into structure: sections, statements with their proofs, labels
//! and references, citations, macros and the bibliography, each anchored to
//! a file and a line, together with instant diagnostics (unclosed
//! environments, undefined references and citations). Statements and proofs
//! are also converted to plain text, which is what Kurt's paper analysis
//! reads.
//!
//! The crate also compiles documents with the installed engine (`latexmk`,
//! Tectonic or a plain engine), reads the log back into diagnostics, and
//! moves between source lines and PDF positions with SyncTeX.

pub mod bib;
pub mod detex;
pub mod doc;
pub mod encoding;
pub mod engine;
pub mod lex;
pub mod log;
pub mod synctex;

pub use bib::{Bib, BibItem, Wanted};
pub use detex::{Context, Macro, detex, readable};
pub use doc::{
    Chunk, Diagnostic, Flat, Label, Loc, Proof, Section, Severity, Statement, TexDoc, find_root, parse, parse_with,
};
pub use engine::{CompileError, CompileResult, Engine, Program};
pub use log::{LogItem, LogSummary};
pub use synctex::{PdfSpot, SourceSpot};
