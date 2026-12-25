//! The register of concept IDs, `kb/ids.toml`: every ID Kurt has ever given,
//! with the symbol of the concept it was given to then, and the concepts
//! that were retired, with why and the IDs of those that took their place.
//! Lines are only ever added to it: an ID is given once, never changed and
//! never given again, and a retired concept's ID still says what became of
//! it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Register {
    /// Each ID ever given, and the symbol of the concept it was given to.
    #[serde(default)]
    pub given: BTreeMap<String, String>,
    #[serde(default)]
    pub retired: Vec<Retired>,
}

/// A concept that left the knowledge base, and what became of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Retired {
    pub id: String,
    /// The symbol it had last.
    pub symbol: String,
    pub name: String,
    /// When, as `YYYY-MM-DD`.
    pub date: String,
    pub reason: Reason,
    /// The IDs of the concepts that took its place.
    #[serde(default)]
    pub successors: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Why a concept was retired (Math 2.0's reasons).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reason {
    /// It was the same as another concept.
    Duplicate,
    /// What it said was not so.
    False,
    /// It does not belong in the knowledge base.
    OutOfScope,
    /// It was divided into several.
    Split,
    /// It was joined with others into one.
    Merged,
}

impl Reason {
    /// Why, in words, with the concepts that took its place: "merged into
    /// IND-CCA".
    pub fn say(self, successors: &str) -> String {
        let see = if successors.is_empty() { String::new() } else { format!("; see {successors}") };
        match (self, successors.is_empty()) {
            (Reason::Duplicate, false) => format!("a duplicate of {successors}"),
            (Reason::Split, false) => format!("split into {successors}"),
            (Reason::Merged, false) => format!("merged into {successors}"),
            (Reason::Duplicate, true) => "a duplicate".into(),
            (Reason::Split, true) => "split".into(),
            (Reason::Merged, true) => "merged".into(),
            (Reason::False, _) => format!("found to be false{see}"),
            (Reason::OutOfScope, _) => format!("out of the scope of the knowledge base{see}"),
        }
    }
}

impl Register {
    /// A register as `kb/ids.toml` writes it.
    pub fn from_toml(text: &str) -> Result<Register, String> {
        toml::from_str(text).map_err(|e| e.to_string())
    }

    pub fn retired(&self, id: &str) -> Option<&Retired> {
        self.retired.iter().find(|r| r.id == id)
    }

    /// What `self` has taken away of `before`, an earlier register: IDs no
    /// longer given, or given to another symbol, and retired IDs no longer
    /// retired. Empty if every line of `before` is kept.
    pub fn taken_away(&self, before: &Register) -> Vec<String> {
        let mut out = Vec::new();
        for (id, symbol) in &before.given {
            match self.given.get(id) {
                None => out.push(format!("`{id}`, given to `{symbol}`, is no longer in the register")),
                Some(now) if now != symbol => {
                    out.push(format!("`{id}` was given to `{symbol}`, but the register now gives it to `{now}`"))
                }
                Some(_) => {}
            }
        }
        for r in &before.retired {
            if self.retired(&r.id).is_none() {
                out.push(format!("`{}` was retired, but the register no longer says so", r.id));
            }
        }
        out
    }
}

/// Whether `date` is written `YYYY-MM-DD`.
pub(crate) fn is_date(date: &str) -> bool {
    let b = date.as_bytes();
    let digits = |r: std::ops::Range<usize>| b[r].iter().all(u8::is_ascii_digit);
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' || !digits(0..4) || !digits(5..7) || !digits(8..10) {
        return false;
    }
    let month: u32 = date[5..7].parse().unwrap_or(0);
    let day: u32 = date[8..10].parse().unwrap_or(0);
    (1..=12).contains(&month) && (1..=31).contains(&day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_given_stays_given() {
        let before: Register = toml::from_str(
            r#"
            [given]
            "4FQ2KX" = "owf"
            "7ABCDE" = "prg"
            [[retired]]
            id = "7ABCDE"
            symbol = "prg"
            name = "Pseudorandom generator"
            date = "2027-01-02"
            reason = "merged"
            successors = ["4FQ2KX"]
            "#,
        )
        .unwrap();
        assert!(before.taken_away(&before).is_empty());
        let mut later = before.clone();
        later.given.insert("9ZZZZZ".into(), "new".into());
        assert!(later.taken_away(&before).is_empty(), "lines may be added");
        let mut moved = before.clone();
        moved.given.insert("4FQ2KX".into(), "owp".into());
        moved.retired.clear();
        assert_eq!(moved.taken_away(&before).len(), 2);
        let mut gone = before.clone();
        gone.given.remove("4FQ2KX");
        assert_eq!(gone.taken_away(&before).len(), 1);
    }

    #[test]
    fn dates_are_written_one_way() {
        assert!(is_date("2026-12-25"));
        assert!(!is_date("2026-13-01"));
        assert!(!is_date("25/12/2026"));
    }
}
