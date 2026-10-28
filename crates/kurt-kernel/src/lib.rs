//! # kurt-kernel
//!
//! The trusted core of Kurt. Everything else in the system (the knowledge
//! base loader, the inference engine, the paper analyser, the language-model
//! oracle) is untrusted and may only *propose* derivations; a claim is shown as
//! established only after [`check`] accepts its [`Certificate`].
//!
//! The kernel is deliberately small and does no search, following the de
//! Bruijn criterion: a proof checker should be simple enough to be audited by
//! hand.

pub mod builtin;
pub mod proof;
pub mod term;
pub mod theory;

pub use proof::{CERT_FORMAT, Certificate, CheckError, Checked, Justification, Line, check};
pub use term::{Subst, Term, TermError, is_symbol_name, is_variable_name};
pub use theory::{Fact, Meta, Rule, Status, THEORY_FORMAT, Theory, TheoryError, sha256_tagged};
