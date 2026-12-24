//! Advice templates and their rendering.

use crate::KnowledgeBase;
use crate::maps::{noun, sentence};
use kurt_kernel::Term;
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
    /// "and" or "or": advice that differs only in its last argument is one
    /// piece of advice, which lists them.
    #[serde(default)]
    pub list: Option<String>,
}

/// An argument of advice in words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Words {
    /// "One-way function"
    pub title: String,
    /// "one-way functions"
    pub noun: String,
    /// Whether the noun takes a verb in the plural.
    pub many: bool,
}

impl Words {
    pub fn of(kb: &KnowledgeBase, what: &Term) -> Words {
        let (noun, many) = noun(kb, what);
        Words { title: kb.display(what), noun, many }
    }

    /// "a, b and c"
    pub fn listed(items: &[Words], with: &str) -> Words {
        let join = |of: fn(&Words) -> &str| match items {
            [] => String::new(),
            [one] => of(one).to_string(),
            [init @ .., last] => {
                format!("{} {with} {}", init.iter().map(of).collect::<Vec<_>>().join(", "), of(last))
            }
        };
        Words {
            title: join(|w| &w.title),
            noun: join(|w| &w.noun),
            many: items.len() > 1 && with == "and" || items.last().is_some_and(|w| w.many),
        }
    }
}

impl AdviceTemplate {
    /// Puts the arguments into a text. `{0}` is the first within a sentence,
    /// `{0!}` its name as a title, `{0:is|are}` a verb that agrees with it.
    pub fn fill(template: &str, args: &[Words]) -> String {
        let mut out = String::new();
        let mut rest = template;
        while let Some(open) = rest.find('{') {
            let Some(len) = rest[open..].find('}') else { break };
            out.push_str(&rest[..open]);
            let inside = &rest[open + 1..open + len];
            rest = &rest[open + len + 1..];
            let digits = inside.chars().take_while(char::is_ascii_digit).count();
            let (index, how) = inside.split_at(digits);
            let Some(word) = index.parse().ok().and_then(|i: usize| args.get(i)) else {
                out.push_str(&format!("{{{inside}}}"));
                continue;
            };
            if how == "!" {
                out.push_str(&word.title);
            } else if let Some((one, several)) = how.strip_prefix(':').and_then(|v| v.split_once('|')) {
                out.push_str(if word.many { several } else { one });
            } else if out.is_empty() || out.ends_with(". ") {
                out.push_str(&sentence(&word.noun));
            } else {
                out.push_str(&word.noun);
            }
        }
        out + rest
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn puts_names_into_sentences() {
        let kb = KnowledgeBase::load().unwrap();
        let words = |id: &str| Words::of(&kb, &Term::sym(id));
        let (owf, dl, kzg) = (words("owf"), words("dl"), words("kzg"));
        let say = |t: &str| AdviceTemplate::fill(t, &[owf.clone(), dl.clone(), kzg.clone()]);
        assert_eq!(say("{1} is broken."), "Discrete logarithm is broken.");
        assert_eq!(
            say("It uses {1}. {0} {0:is|are} enough."),
            "It uses discrete logarithm. One-way functions are enough."
        );
        assert_eq!(say("{1!} → {2!}, {3}"), "Discrete logarithm → KZG polynomial commitment, {3}");
        let both = Words::listed(&[owf.clone(), dl.clone()], "and");
        assert_eq!((both.noun.as_str(), both.many), ("one-way functions and discrete logarithm", true));
        assert!(!Words::listed(&[dl.clone(), dl], "or").many);
        assert_eq!(Words::listed(std::slice::from_ref(&owf), "and"), owf);
        // Every template can be filled in.
        for (key, t) in kb.advice_templates() {
            let args = [words("ddh"), words("lwe"), words("sis")];
            for text in [&t.title, &t.text] {
                let filled = AdviceTemplate::fill(text, &args);
                assert!(!filled.contains(['{', '}']), "{key}: {filled}");
            }
        }
    }
}
