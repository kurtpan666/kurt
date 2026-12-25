//! Concept recognition in free text.
//!
//! Terms such as "one-way function" are found whatever their capitals,
//! acronyms and the names of single things only as they are written: "STARK"
//! and "UP" are concepts, "in stark contrast" and "sum up" are not. What a
//! person types into a field may leave the capitals out, see
//! [`Lexicon::find_typed`]. All are matched on word boundaries; of candidates
//! that overlap, the earliest counts, then the longest. A class named by one
//! letter, such as P, is only seen where the words around it speak of classes.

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
    /// Acronyms and names again, for text in which capitals do not count.
    typed: Option<AhoCorasick>,
    typed_targets: Vec<usize>,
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
        // Every form in small letters, to tell when two concepts share one.
        let mut owner: HashMap<String, usize> = HashMap::new();
        let mut folded: HashMap<String, (String, usize)> = HashMap::new();
        let mut exact: HashMap<String, usize> = HashMap::new();
        let mut typed: HashMap<String, usize> = HashMap::new();
        let mut clashes: HashMap<String, Vec<String>> = HashMap::new();
        let mut clash = |form: &str, first: usize, second: &Concept| {
            let list = clashes.entry(form.to_string()).or_default();
            if list.is_empty() {
                list.push(concepts[first].id.clone());
            }
            list.push(second.id.clone());
        };

        // Other spellings, which never override one that is listed.
        let mut variants: Vec<(String, usize)> = Vec::new();
        let mut spellings: Vec<(String, usize)> = Vec::new();
        for (ci, c) in concepts.iter().enumerate() {
            let small: Vec<String> =
                c.aliases.iter().map(|a| normalize(a)).filter(|a| *a == a.to_lowercase()).collect();
            let mut add = |raw: &str| {
                let norm = normalize(raw);
                // A single letter is a variable far more often than a class.
                if norm.trim().chars().count() < 2 {
                    return;
                }
                let key = norm.to_ascii_lowercase();
                match owner.get(&key) {
                    Some(&other) if other != ci => return clash(&key, other, c),
                    _ => owner.insert(key.clone(), ci),
                };
                if is_a_name(c.kind, &norm) && !small.contains(&key) {
                    spellings.extend(spellings_of(&norm).map(|s| (s, ci)));
                    typed.entry(key).or_insert(ci);
                    exact.entry(norm).or_insert(ci);
                } else {
                    folded.entry(key).or_insert((norm, ci));
                }
            };
            add(&c.name);
            // Kurt speaks of "hard-core predicates", and so may others.
            if c.kind == Kind::Primitive {
                let names = [&c.name].into_iter().chain(&c.aliases).filter(|n| n.contains(' '));
                variants.extend(names.map(|n| (plural_of(n), ci)));
            }
            for a in &c.aliases {
                add(a);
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
                typed.entry(norm.to_ascii_lowercase()).or_insert(ci);
                match exact.get(&norm) {
                    Some(&other) if other != ci => clash(&norm, other, c),
                    Some(_) => {}
                    None => {
                        exact.insert(norm, ci);
                    }
                }
            }
        }
        for (raw, ci) in variants {
            let norm = normalize(&raw);
            folded.entry(norm.to_ascii_lowercase()).or_insert((norm, ci));
        }
        for (norm, ci) in spellings {
            exact.entry(norm).or_insert(ci);
        }

        let (folded_patterns, folded_targets) = sorted(folded.into_values().collect());
        let (exact_patterns, exact_targets) = sorted(exact.into_iter().collect());
        let (typed_patterns, typed_targets) = sorted(typed.into_iter().collect());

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
                typed: build(&typed_patterns, true),
                typed_targets,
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
        self.mentions(norm, false)
    }

    /// Like [`Lexicon::find`] for what a person types into a field, a
    /// question or a tag: "lwe" and "stark" are LWE and STARK there.
    pub fn find_typed(&self, text: &str) -> (String, Vec<Mention>) {
        let norm = normalize(text);
        let mentions = self.mentions(&norm, true);
        (norm, mentions)
    }

    fn mentions(&self, norm: &str, typed: bool) -> Vec<Mention> {
        let mut cands: Vec<(usize, usize, usize)> = Vec::new();
        let mut collect = |ac: &Option<AhoCorasick>, targets: &[usize], but: fn(&str, usize, usize) -> bool| {
            if let Some(ac) = ac {
                for m in ac.find_overlapping_iter(norm) {
                    let (s, e) = (m.start(), m.end());
                    if on_boundary(norm, s, e) && !among_more_names(norm, s, e) && !but(norm, s, e) {
                        cands.push((s, e, targets[m.pattern().as_usize()]));
                    }
                }
            }
        };
        collect(&self.folded, &self.folded_targets, |_, _, _| false);
        collect(&self.exact, &self.exact_targets, ends_an_address);
        if typed {
            collect(&self.typed, &self.typed_targets, only_a_word);
        }
        for (s, letter) in norm.char_indices() {
            if let Some((_, ci)) = self.letters.iter().find(|(l, _)| *l == letter)
                && names_a_class(norm, s, s + 1)
            {
                cands.push((s, s + 1, *ci));
            }
        }
        // A stable sort: of the same words, what is written as listed counts.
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

/// Patterns with their concepts, in a fixed order.
fn sorted(mut forms: Vec<(String, usize)>) -> (Vec<String>, Vec<usize>) {
    forms.sort();
    forms.into_iter().unzip()
}

/// Whether a form is the name of one thing, as "Lean", "Halo" and "UP" are:
/// in small letters it would be another word.
fn is_a_name(kind: Kind, form: &str) -> bool {
    !form.contains([' ', '-'])
        && match kind {
            Kind::Class => form.contains(char::is_uppercase),
            Kind::Construction | Kind::Protocol | Kind::Tool => form.starts_with(char::is_uppercase),
            _ => false,
        }
}

/// How else a name is written: in capitals, as in a heading, and with only
/// the first letter large, as "Elgamal" for "ElGamal".
fn spellings_of(name: &str) -> impl Iterator<Item = String> {
    let mixed = name.contains(char::is_lowercase);
    let first_only = name.chars().next().map(|c| {
        let rest = &name[c.len_utf8()..];
        format!("{}{}", c.to_uppercase(), rest.to_lowercase())
    });
    mixed.then(|| name.to_uppercase()).into_iter().chain(first_only.filter(|_| mixed))
}

/// Whether two capitals are a state after its town: "Cambridge, MA 02139".
fn ends_an_address(text: &str, start: usize, end: usize) -> bool {
    let town = || {
        let before = text[..start].trim_end().strip_suffix(',')?;
        before.rsplit(|c: char| !c.is_alphabetic()).next()
    };
    matches!(&text[start..end], "MA" | "NC" | "WI")
        && town().is_some_and(|t| t.starts_with(char::is_uppercase) && t.contains(char::is_lowercase))
}

/// Whether small letters that could be a name are only a word of the
/// sentence: "do we know", "am I right", "up to a constant".
fn only_a_word(text: &str, start: usize, end: usize) -> bool {
    let before = text[..start].split_whitespace().next_back().unwrap_or("");
    let after = text[end..].split_whitespace().next().unwrap_or("");
    match &text[start..end] {
        "we" => true,
        "am" => before.eq_ignore_ascii_case("i") || after.eq_ignore_ascii_case("i"),
        "Am" => after.eq_ignore_ascii_case("i"),
        "up" => after == "to" || ["add", "adds", "end", "set", "sum", "sums"].contains(&before),
        "re" => text[end..].starts_with('-'),
        _ => false,
    }
}

fn on_boundary(text: &str, start: usize, end: usize) -> bool {
    let before = text[..start].chars().next_back();
    let after = text[end..].chars().next();
    let ok = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
    ok(before) && ok(after)
}

/// Whether names joined by hyphens are only some of those that stand there:
/// "Goldwasser-Micali" in "Goldwasser-Micali-Rackoff" is no encryption.
fn among_more_names(text: &str, start: usize, end: usize) -> bool {
    let is_name = |w: &str| {
        let mut letters = w.chars();
        letters.next().is_some_and(char::is_uppercase) && letters.next().is_some_and(char::is_lowercase)
    };
    let of_letters = |c: char| !c.is_alphabetic();
    let (mut words, mut back) = (text[start..end].split(' '), text[start..end].rsplit(' '));
    let joined = |w: Option<&str>| w.is_some_and(|w| w.contains('-') && w.split('-').all(is_name));
    let before = || text[..start].strip_suffix('-').and_then(|b| b.rsplit(of_letters).next());
    let after = || text[end..].strip_prefix('-').and_then(|a| a.split(of_letters).next());
    joined(words.next()) && before().is_some_and(is_name) || joined(back.next()) && after().is_some_and(is_name)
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
            uid: None,
            was: vec![],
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
            same_as: Default::default(),
            close_to: vec![],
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
    fn names_among_more_names() {
        let cs = [
            concept("gm", &["Goldwasser-Micali", "Goldwasser-Micali cryptosystem"], &[]),
            concept("ggm", &["Goldreich-Goldwasser-Micali"], &[]),
            concept("ddh", &["decisional Diffie-Hellman"], &["DDH"]),
        ];
        let (lex, _) = Lexicon::build(&cs);
        let found = |t: &str| lex.find(t).1.into_iter().map(|m| m.concept).collect::<Vec<_>>();
        assert_eq!(found("the Goldwasser\u{2013}Micali cryptosystem, and Goldwasser-Micali."), ["gm", "gm"]);
        assert_eq!(found("Goldwasser-Micali-style, a non-Goldwasser-Micali scheme"), ["gm", "gm"]);
        assert_eq!(found("the Goldreich-Goldwasser-Micali tree"), ["ggm"]);
        assert!(found("Goldwasser-Micali-Rackoff, Goldwasser-Micali-Rivest, Blum-Goldwasser-Micali").is_empty());
        assert_eq!(found("the DDH-Schnorr and decisional Diffie-Hellman problems"), ["ddh", "ddh"]);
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
    fn names_are_found_as_they_are_written() {
        let named = |id: &str, kind: Kind, forms: &[&str]| Concept {
            name: forms[0].into(),
            kind,
            ..concept(id, forms, if kind == Kind::Class { &forms[..1] } else { &[] })
        };
        let cs = [
            named("up", Kind::Class, &["UP"]),
            named("ma", Kind::Class, &["MA"]),
            named("conp", Kind::Class, &["coNP"]),
            named("l", Kind::Class, &["LOGSPACE", "logspace"]),
            named("stark", Kind::Construction, &["STARK", "STARKs", "AIR"]),
            named("elgamal", Kind::Construction, &["ElGamal"]),
            named("sonic", Kind::Construction, &["Sonic"]),
            named("plookup", Kind::Construction, &["Plookup", "plookup"]),
            named("lean", Kind::Tool, &["Lean", "Lean 4"]),
            named("binding", Kind::Notion, &["Binding"]),
            Concept { name: "Witness encryption".into(), ..concept("we", &[], &["WE"]) },
            Concept { name: "One-way function".into(), ..concept("owf", &[], &["OWF"]) },
        ];
        let (lex, clashes) = Lexicon::build(&cs);
        assert!(clashes.is_empty(), "{clashes:?}");
        let ids = |(_, ms): (String, Vec<Mention>)| ms.into_iter().map(|m| m.concept).collect::<Vec<_>>();

        for text in [
            "in stark contrast",
            "we sum up",
            "Up to here",
            "lean on it",
            "air-gapped",
            "supersonic, sonic booms",
            "Air",
        ] {
            assert!(ids(lex.find(text)).is_empty(), "{text}: {:?}", ids(lex.find(text)));
        }
        let text =
            "UP and MA in coNP; Logspace; the AIR of a STARK; Elgamal, ELGAMAL and SONIC; plookup in Lean, binding";
        let all =
            ["up", "ma", "conp", "l", "stark", "stark", "elgamal", "elgamal", "sonic", "plookup", "lean", "binding"];
        assert_eq!(ids(lex.find(text)), all);

        // A town is no class.
        assert!(ids(lex.find("MIT, Cambridge, MA 02139, USA")).is_empty());
        assert_eq!(ids(lex.find("NP, MA, and coNP, MA")), ["ma", "conp", "ma"]);

        // Someone who types a question need not reach for the shift key.
        assert_eq!(ids(lex.find_typed("is up in conp")), ["up", "conp"]);
        assert_eq!(ids(lex.find_typed("does owf give a stark in lean 4")), ["owf", "stark", "lean"]);
        assert_eq!(ids(lex.find_typed("do we know, up to a constant, what adds up")), [""; 0]);
        assert_eq!(ids(lex.find_typed("is WE a STARK")), ["we", "stark"]);

        // The interface goes by the same table.
        let forms: Vec<_> = lex.surface_forms().collect();
        assert!(forms.contains(&("UP", "up", true)) && forms.contains(&("SONIC", "sonic", true)));
        assert!(forms.contains(&("plookup", "plookup", false)) && forms.contains(&("lean 4", "lean", false)));
        assert!(!forms.iter().any(|(form, _, exact)| !exact && ["up", "lean", "stark"].contains(form)));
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
