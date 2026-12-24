//! Concept recognition in free text.
//!
//! Aliases are matched ASCII-case-insensitively, acronyms case-sensitively,
//! both on word boundaries. Overlapping candidates are resolved by preferring
//! the earliest, then the longest, match. A class named by one letter, such as
//! P, is only seen where the words around it speak of classes.

use std::collections::HashMap;

use aho_corasick::{AhoCorasick, AhoCorasickBuilder, MatchKind};
use serde::Serialize;

use crate::concepts::{Concept, Kind};
use crate::maps::plural_of;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Mention {
    pub concept: String,
    /// Byte offsets into the normalised text.
    pub start: usize,
    pub end: usize,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct Lexicon {
    folded: Option<AhoCorasick>,
    folded_targets: Vec<usize>,
    exact: Option<AhoCorasick>,
    exact_targets: Vec<usize>,
    ids: Vec<String>,
    /// Classes named by a single letter: P, L, E.
    letters: Vec<(char, usize)>,
    /// Every surface form: (text, concept index, matched case-sensitively).
    forms: Vec<(String, usize, bool)>,
}

/// An alias that maps to more than one concept.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AliasClash {
    pub alias: String,
    pub concepts: Vec<String>,
}

impl Lexicon {
    pub fn build(concepts: &[Concept]) -> (Lexicon, Vec<AliasClash>) {
        let mut folded: HashMap<String, (String, usize)> = HashMap::new();
        let mut exact: HashMap<String, usize> = HashMap::new();
        let mut clashes: HashMap<String, Vec<String>> = HashMap::new();

        let mut variants: Vec<(String, usize)> = Vec::new();
        for (ci, c) in concepts.iter().enumerate() {
            let mut add_folded = |raw: &str| {
                let norm = normalize(raw);
                // A single letter is a variable far more often than a class.
                if norm.trim().chars().count() < 2 {
                    return;
                }
                let key = norm.to_ascii_lowercase();
                match folded.get(&key) {
                    Some((_, other)) if *other != ci => {
                        let list = clashes.entry(key.clone()).or_default();
                        if list.is_empty() {
                            list.push(concepts[*other].id.clone());
                        }
                        list.push(c.id.clone());
                    }
                    Some(_) => {}
                    None => {
                        folded.insert(key, (norm, ci));
                    }
                }
            };
            add_folded(&c.name);
            // Kurt speaks of "hard-core predicates", and so may others.
            if c.kind == Kind::Primitive {
                let names = [&c.name].into_iter().chain(&c.aliases).filter(|n| n.contains(' '));
                variants.extend(names.map(|n| (plural_of(n), ci)));
            }
            for a in &c.aliases {
                add_folded(a);
                // PDF extraction often drops or splits hyphens at line ends
                // ("public-\nkey" becomes "publickey"), so also accept the
                // joined and spaced spellings of hyphenated aliases.
                if a.contains('-') && a.len() > 6 {
                    variants.push((a.replace('-', ""), ci));
                    variants.push((a.replace('-', " "), ci));
                }
            }
            for a in &c.acronyms {
                let norm = normalize(a);
                match exact.get(&norm) {
                    Some(&other) if other != ci => {
                        let list = clashes.entry(norm.clone()).or_default();
                        if list.is_empty() {
                            list.push(concepts[other].id.clone());
                        }
                        list.push(c.id.clone());
                    }
                    Some(_) => {}
                    None => {
                        exact.insert(norm, ci);
                    }
                }
            }
        }

        // Spelling variants never override a real alias.
        for (raw, ci) in variants {
            let norm = normalize(&raw);
            folded.entry(norm.to_ascii_lowercase()).or_insert((norm, ci));
        }

        let mut folded_patterns = Vec::new();
        let mut folded_targets = Vec::new();
        let mut fold_keys: Vec<_> = folded.into_iter().collect();
        fold_keys.sort();
        for (_, (pat, ci)) in fold_keys {
            folded_patterns.push(pat);
            folded_targets.push(ci);
        }
        let mut exact_patterns = Vec::new();
        let mut exact_targets = Vec::new();
        let mut exact_keys: Vec<_> = exact.into_iter().collect();
        exact_keys.sort();
        for (pat, ci) in exact_keys {
            exact_patterns.push(pat);
            exact_targets.push(ci);
        }

        let build = |pats: &[String], fold: bool| -> Option<AhoCorasick> {
            if pats.is_empty() {
                return None;
            }
            AhoCorasickBuilder::new().ascii_case_insensitive(fold).match_kind(MatchKind::Standard).build(pats).ok()
        };

        let forms: Vec<(String, usize, bool)> = folded_patterns
            .iter()
            .zip(&folded_targets)
            .map(|(p, &t)| (p.to_ascii_lowercase(), t, false))
            .chain(exact_patterns.iter().zip(&exact_targets).map(|(p, &t)| (p.clone(), t, true)))
            .collect();

        let mut clash_list: Vec<AliasClash> =
            clashes.into_iter().map(|(alias, concepts)| AliasClash { alias, concepts }).collect();
        clash_list.sort_by(|a, b| a.alias.cmp(&b.alias));

        (
            Lexicon {
                folded: build(&folded_patterns, true),
                folded_targets,
                exact: build(&exact_patterns, false),
                exact_targets,
                ids: concepts.iter().map(|c| c.id.clone()).collect(),
                letters: concepts
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| c.kind == Kind::Class && c.name.len() == 1)
                    .filter_map(|(i, c)| Some((c.name.chars().next()?, i)))
                    .collect(),
                forms,
            },
            clash_list,
        )
    }

    /// The surface forms the lexicon matches: the text (lower-cased unless
    /// it is matched case-sensitively), the concept, and whether the match
    /// is case-sensitive. An interface can use them to recognise concepts
    /// under the pointer without asking the server.
    pub fn surface_forms(&self) -> impl Iterator<Item = (&str, &str, bool)> + '_ {
        self.forms.iter().map(|(text, ci, exact)| (text.as_str(), self.ids[*ci].as_str(), *exact))
    }

    /// Finds concept mentions in `text`, which is normalised first. Offsets
    /// refer to the normalised text, which is also returned.
    pub fn find(&self, text: &str) -> (String, Vec<Mention>) {
        let norm = normalize(text);
        let mentions = self.find_normalized(&norm);
        (norm, mentions)
    }

    /// Like [`Lexicon::find`] for text that is already normalised.
    pub fn find_normalized(&self, norm: &str) -> Vec<Mention> {
        let mut cands: Vec<(usize, usize, usize)> = Vec::new();
        let mut collect = |ac: &Option<AhoCorasick>, targets: &[usize]| {
            if let Some(ac) = ac {
                for m in ac.find_overlapping_iter(norm) {
                    let (s, e) = (m.start(), m.end());
                    if on_boundary(norm, s, e) {
                        cands.push((s, e, targets[m.pattern().as_usize()]));
                    }
                }
            }
        };
        collect(&self.folded, &self.folded_targets);
        collect(&self.exact, &self.exact_targets);
        for (s, letter) in norm.char_indices() {
            if let Some((_, ci)) = self.letters.iter().find(|(l, _)| *l == letter)
                && names_a_class(norm, s, s + 1)
            {
                cands.push((s, s + 1, *ci));
            }
        }
        cands.sort_by(|a, b| a.0.cmp(&b.0).then((b.1 - b.0).cmp(&(a.1 - a.0))));
        let mut out = Vec::new();
        let mut covered = 0usize;
        for (s, e, ci) in cands {
            if s < covered {
                continue;
            }
            out.push(Mention { concept: self.ids[ci].clone(), start: s, end: e, text: norm[s..e].to_string() });
            covered = e;
        }
        out
    }
}

fn on_boundary(text: &str, start: usize, end: usize) -> bool {
    let before = text[..start].chars().next_back();
    let after = text[end..].chars().next();
    let ok = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
    ok(before) && ok(after)
}

/// Whether the letter at `start..end` is a complexity class: "the class P",
/// "problems in P", "P-complete", "L ⊆ NL", "BPP = P".
fn names_a_class(text: &str, start: usize, end: usize) -> bool {
    const RELATIONS: [char; 8] = ['⊆', '⊂', '⊊', '⊄', '⊈', '⊇', '=', '≠'];
    if !on_boundary(text, start, end) {
        return false;
    }
    let (before, after) = (text[..start].trim_end(), &text[end..]);
    let is_class = |w: &str| w.len() > 1 && w.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '/');
    let word = |s: &str| s.split_whitespace().next().unwrap_or("").trim_end_matches(['.', ',', ';', ')']).to_string();
    let last = |s: &str| s.split_whitespace().next_back().unwrap_or("").trim_start_matches('(').to_string();
    let lower = before.to_ascii_lowercase();
    ["class", "classes", "languages in", "problems in", "language in", "problem in"]
        .iter()
        .any(|w| lower.strip_suffix(w).is_some_and(|rest| !rest.ends_with(char::is_alphanumeric)))
        || after.starts_with("-complete")
        || after.starts_with("-hard")
        || after.trim_start().strip_prefix(RELATIONS).is_some_and(|rest| is_class(&word(rest)))
        || before.strip_suffix(RELATIONS).is_some_and(|rest| is_class(&last(rest)))
}

/// Normalises typography so that aliases match text extracted from PDFs:
/// ligatures, dashes, quotes, non-breaking and zero-width spaces.
pub fn normalize(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\u{FB00}' => out.push_str("ff"),
            '\u{FB01}' => out.push_str("fi"),
            '\u{FB02}' => out.push_str("fl"),
            '\u{FB03}' => out.push_str("ffi"),
            '\u{FB04}' => out.push_str("ffl"),
            '\u{2010}' | '\u{2011}' | '\u{2012}' | '\u{2013}' | '\u{2014}' | '\u{2212}' => out.push('-'),
            '\u{2018}' | '\u{2019}' | '\u{201B}' => out.push('\''),
            '\u{201C}' | '\u{201D}' => out.push('"'),
            '\u{00A0}' | '\u{2009}' | '\u{202F}' | '\u{2002}' | '\u{2003}' => out.push(' '),
            '\u{200B}' | '\u{00AD}' => {}
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn concept(id: &str, aliases: &[&str], acronyms: &[&str]) -> Concept {
        Concept {
            id: id.into(),
            name: id.into(),
            kind: Kind::Primitive,
            world: None,
            aliases: aliases.iter().map(|s| s.to_string()).collect(),
            acronyms: acronyms.iter().map(|s| s.to_string()).collect(),
            summary: String::new(),
            refs: vec![],
            tags: vec![],
            loss: None,
            refines: None,
            source: String::new(),
        }
    }

    #[test]
    fn finds_longest_on_boundaries() {
        let cs = vec![
            concept("owf", &["one-way function", "one-way functions"], &["OWF", "OWFs"]),
            concept("owp", &["one-way permutation"], &["OWP"]),
            concept("rom", &["random oracle model"], &["ROM"]),
            concept("random_oracle", &["random oracle"], &[]),
            concept("snark", &[], &["SNARK", "SNARKs"]),
            concept("zk_snark", &["zk-SNARK"], &[]),
        ];
        let (lex, clashes) = Lexicon::build(&cs);
        assert!(clashes.is_empty());
        let text = "Assuming One\u{2010}Way Functions (OWFs) exist, in the random oracle model a zk-SNARK exists; OWFish and ROMs are not words.";
        let (_, ms) = lex.find(text);
        let ids: Vec<&str> = ms.iter().map(|m| m.concept.as_str()).collect();
        assert_eq!(ids, vec!["owf", "owf", "rom", "zk_snark"]);
    }

    #[test]
    fn letters_are_classes_only_among_classes() {
        let class = |id: &str, name: &str| Concept { name: name.into(), kind: Kind::Class, ..concept(id, &[], &[]) };
        let (lex, _) = Lexicon::build(&[class("p", "P"), class("l", "L"), class("nl", "NL")]);
        let found = |t: &str| lex.find(t).1.into_iter().map(|m| m.concept).collect::<Vec<_>>();
        for text in ["the class P", "Problems in P are easy", "BPP = P.", "a P-complete language", "whether P ≠ NP"] {
            assert_eq!(found(text), ["p"], "{text}");
        }
        assert_eq!(found("L ⊆ NL"), ["l", "nl"]);
        for text in
            ["the prover P sends p", "k intervals of length L", "x = P(r)", "let P = [0, L]", "Pr[E] ≤ ε", "P' ≠ P"]
        {
            assert!(found(text).is_empty(), "{text}: {:?}", found(text));
        }
    }

    #[test]
    fn reports_clashes() {
        let cs = vec![concept("a", &["foo"], &[]), concept("b", &["Foo"], &[])];
        let (_, clashes) = Lexicon::build(&cs);
        assert_eq!(clashes.len(), 1);
        assert_eq!(clashes[0].concepts, vec!["a", "b"]);
    }

    #[test]
    fn normalizes_ligatures() {
        assert_eq!(normalize("e\u{FB03}cient \u{2013} ok"), "efficient - ok");
    }
}
