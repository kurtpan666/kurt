//! Advice templates and their rendering.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Info,
    Suggestion,
    Caution,
    Warning,
    Critical,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdviceTemplate {
    #[serde(default)]
    pub key: String,
    pub title: String,
    pub severity: Severity,
    pub category: String,
    pub text: String,
    #[serde(default)]
    pub refs: Vec<String>,
}

impl AdviceTemplate {
    /// Substitutes `{0}`, `{1}`, ... with `args`.
    pub fn fill(template: &str, args: &[String]) -> String {
        let mut out = template.to_string();
        for (i, a) in args.iter().enumerate() {
            out = out.replace(&format!("{{{i}}}"), a);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_placeholders() {
        assert_eq!(AdviceTemplate::fill("{0} → {1} ({0})", &["KZG".into(), "FRI".into()]), "KZG → FRI (KZG)");
    }
}
