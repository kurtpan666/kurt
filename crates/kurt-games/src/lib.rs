//! # kurt-games
//!
//! Machine-checked bookkeeping for game-hopping proofs. A proof sketch in the
//! `.hop` language lists games, the hops between them with their
//! justifications (reductions, identical-until-bad, statistical arguments)
//! and the claimed bound. Kurt chains the hops, adds up the bounds exactly,
//! checks the claim, decides whether the advantage is negligible (and why),
//! evaluates concrete security, plants errors to see whether the claim would
//! notice them, and exports an EasyCrypt skeleton and an SMT-LIB check.
//!
//! What is checked is the arithmetic of the proof, not the hops themselves:
//! each hop remains a lemma to be proven, which is exactly what the EasyCrypt
//! skeleton asks for.

pub mod check;
pub mod dsl;
pub mod export;
pub mod expr;
pub mod margins;
pub mod planted;
pub mod poly;
pub mod rational;

pub use check::{
    Analysis, ClaimCheck, ConcreteReport, Negligibility, Report, Step, TermInfo, analyse, check_proof, check_source,
};
pub use dsl::{DslError, ProofSpec, parse_proofs};
pub use margins::Margins;
pub use planted::Planted;
