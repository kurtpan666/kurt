//! # kurt-logic
//!
//! The untrusted half of Kurt's reasoning stack: the Kurt Logic surface
//! language, a semi-naive bottom-up engine that records provenance, and
//! "why not" explanations. Every positive answer it gives comes with a
//! certificate that `kurt-kernel` re-checks independently.

pub mod engine;
pub mod explain;
pub mod syntax;

pub use engine::{Answer, EngineError, Entry, FactId, Limits, Model, Origin, Premise};
pub use explain::{Attempt, WhyNot, why_not};
pub use syntax::{Annotations, Clause, ClauseKind, Diagnostic, Pos, Program, parse_file, parse_query};
