//! Finding the concept that what was typed, or linked to, names: its symbol
//! (`lwe`), its ID (`895FM5`, `kurt://concept/895FM5`), a symbol it went by
//! before, its entry in another system (a Math 2.0 tag, a Wikidata item, an
//! address on the English Wikipedia), its name, an alias or an acronym, or
//! words of its name. The command line, the API, the MCP server and the
//! application all find concepts this way.
//!
//! An ID with a mistyped character is refused, never taken for the ID
//! nearest to it; a retired ID says what became of its concept; and an
//! entry of another system that names nothing here says so.

use crate::concepts::System;
use crate::ids::{self, IdError};
use crate::register::Retired;
use crate::{Concept, KnowledgeBase};

/// What was typed names...
#[derive(Clone, Debug, PartialEq)]
pub enum Resolution<'a> {
    /// ... this concept, by its symbol, its ID, a former symbol, its entry in
    /// another system, or its name.
    Found { concept: &'a Concept, by: By },
    /// ... any of these concepts, best first.
    Several(Vec<&'a Concept>),
    /// ... a concept that was retired, and those that took its place.
    Retired { entry: &'a Retired, successors: Vec<&'a Concept> },
    /// ... a well-formed ID that no concept loaded has: one Kurt never gave
    /// (perhaps a later version did), or one of a concept of someone's own.
    NotGiven { id: String, own: bool },
    /// ... an entry of another system that no concept here is the same as.
    NotHeld { system: System, id: String },
    /// ... an ID with a mistyped character.
    BadId { typed: String, error: IdError },
    /// ... nothing that is known.
    Unknown,
}

/// How what was typed named the concept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum By {
    Symbol,
    Id,
    /// The symbol it went by before.
    Former(String),
    /// Its entry in another system, the same concept there.
    SameAs(System, String),
    /// An entry of another system that is near it, but not the same.
    CloseTo(System, String),
    /// Its name, an alias or an acronym.
    Name,
    /// Words of its name.
    Words,
}

impl By {
    /// What is worth saying of how `c` was found: that a former symbol is
    /// now another, or how an entry of another system that is near it
    /// differs.
    pub fn note(&self, c: &Concept) -> Option<String> {
        match self {
            By::Former(was) => Some(format!("`{was}` is now `{}`.", c.id)),
            By::CloseTo(system, id) => {
                let near = c.close_to.iter().find(|n| n.ids.get(system).is_some_and(|i| system.key(i) == *id));
                let why = near.map(|n| format!(" {}", n.note)).unwrap_or_default();
                Some(format!("{} is near this concept but not the same.{why}", system.label(id)))
            }
            _ => None,
        }
    }

    /// Whether the concept was named, rather than guessed from words of its
    /// name.
    pub fn is_exact(&self) -> bool {
        !matches!(self, By::Words)
    }
}

impl<'a> Resolution<'a> {
    /// The concept, if exactly one was found.
    pub fn concept(&self) -> Option<&'a Concept> {
        match self {
            Resolution::Found { concept, .. } => Some(concept),
            _ => None,
        }
    }

    /// Why no concept was found, in a sentence; `None` if one was.
    pub fn failure(&self, typed: &str) -> Option<String> {
        let typed = typed.trim();
        Some(match self {
            Resolution::Found { .. } => return None,
            Resolution::Several(cs) => {
                let some: Vec<String> = cs.iter().take(6).map(|c| format!("`{}` ({})", c.id, c.name)).collect();
                format!("Several concepts fit `{typed}`: {}.", some.join(", "))
            }
            Resolution::Retired { entry, successors } => retired_sentence(entry, successors),
            Resolution::NotGiven { id, own: true } => format!(
                "`{id}` is the ID of a concept of someone's own (those begin with 0), and none of the concepts \
                 loaded has it."
            ),
            Resolution::NotGiven { id, own: false } => format!(
                "`{id}` is written as a concept ID, but this knowledge base never gave it; it may come from a later \
                 version of Kurt."
            ),
            Resolution::NotHeld { system, id } => format!("No concept here is the same as {}.", system.label(id)),
            Resolution::BadId { typed, error } => format!("`{typed}` is not a concept ID: {error}."),
            Resolution::Unknown => format!(
                "No concept fits `{typed}`; try a name, an acronym, a symbol or an ID, such as \"learning with \
                 errors\", \"LWE\", `lwe` or the ID on the concept's page."
            ),
        })
    }
}

/// What became of a retired ID, in a sentence: "`…` was the ID of IND-CCA1
/// (`ind_cca1`), retired on 2027-03-01: merged into IND-CCA (…)."
pub fn retired_sentence(r: &Retired, successors: &[&Concept]) -> String {
    let into: Vec<String> = successors
        .iter()
        .map(|c| match &c.uid {
            Some(u) => format!("{} ({u})", c.name),
            None => c.name.clone(),
        })
        .collect();
    let mut s = format!(
        "`{}` was the ID of {} (`{}`), retired on {}: {}.",
        r.id,
        r.name,
        r.symbol,
        r.date,
        r.reason.say(&crate::card::list(&into))
    );
    if let Some(note) = &r.note {
        s.push(' ');
        s.push_str(note);
    }
    s
}

impl KnowledgeBase {
    /// The concept that `typed` names, or why there is none.
    pub fn resolve(&self, typed: &str) -> Resolution<'_> {
        let t = unlink(typed.trim());
        let t = t.trim();
        if t.is_empty() {
            return Resolution::Unknown;
        }
        // Its symbol, or one it went by.
        if let Some(c) = self.concept(t) {
            return Resolution::Found { concept: c, by: By::Symbol };
        }
        if let Some(c) = self.concept_formerly(t) {
            return Resolution::Found { concept: c, by: By::Former(t.to_string()) };
        }
        if let Some(r) = self.register().retired.iter().rev().find(|r| r.symbol == t) {
            return self.retired(r);
        }
        // An entry of another system, which may also be shaped like an ID
        // (Math 2.0's six-character tags).
        let elsewhere = elsewhere(t);
        if let Some((system, id)) = &elsewhere
            && let Some(found) = self.held(*system, id)
        {
            return found;
        }
        // An ID.
        let mut bad = None;
        if elsewhere.is_none() && ids::looks_like_id(t) {
            match ids::normalize(t) {
                Ok(id) => return self.by_uid(&id),
                Err(error) => bad = Some(error),
            }
        }
        // Its name, an alias, an acronym, or words of its name.
        let found = self.search_concepts(t);
        match found.as_slice() {
            [] => {}
            [one] => return Resolution::Found { concept: one, by: if one.is_named(t) { By::Name } else { By::Words } },
            [one, two, ..] if one.is_named(t) && !two.is_named(t) => {
                return Resolution::Found { concept: one, by: By::Name };
            }
            _ => return Resolution::Several(found),
        }
        match (elsewhere, bad) {
            (Some((system, id)), _) => Resolution::NotHeld { system, id },
            (None, Some(error)) => Resolution::BadId { typed: t.to_string(), error },
            (None, None) => Resolution::Unknown,
        }
    }

    fn by_uid(&self, id: &str) -> Resolution<'_> {
        if let Some(c) = self.concept_by_uid(id) {
            return Resolution::Found { concept: c, by: By::Id };
        }
        if let Some(r) = self.register().retired(id) {
            return self.retired(r);
        }
        Resolution::NotGiven { id: id.to_string(), own: ids::is_own(id) }
    }

    fn retired<'a>(&'a self, r: &'a Retired) -> Resolution<'a> {
        // A successor may have been retired in its turn: follow it.
        // In the order the register gives them, each retired one in turn
        // replaced by its own.
        let mut successors: Vec<&Concept> = Vec::new();
        let mut todo: Vec<&str> = r.successors.iter().rev().map(String::as_str).collect();
        let mut seen: Vec<&str> = vec![&r.id];
        while let Some(id) = todo.pop() {
            if seen.contains(&id) {
                continue;
            }
            seen.push(id);
            match (self.concept_by_uid(id), self.register().retired(id)) {
                (Some(c), _) if !successors.contains(&c) => successors.push(c),
                (None, Some(next)) => todo.extend(next.successors.iter().rev().map(String::as_str)),
                _ => {}
            }
        }
        Resolution::Retired { entry: r, successors }
    }

    /// The concept `id` of `system` names here: the same concept, or the one
    /// it is near. `None` if there is none.
    fn held(&self, system: System, id: &str) -> Option<Resolution<'_>> {
        if let Some(c) = self.same_as(system, id) {
            return Some(Resolution::Found { concept: c, by: By::SameAs(system, id.to_string()) });
        }
        match self.close_to(system, id).as_slice() {
            [] => None,
            [one] => Some(Resolution::Found { concept: one, by: By::CloseTo(system, id.to_string()) }),
            many => Some(Resolution::Several(many.to_vec())),
        }
    }
}

impl Concept {
    /// Whether `typed` is its name, an alias or an acronym, case aside.
    pub fn is_named(&self, typed: &str) -> bool {
        let typed = typed.trim().to_lowercase();
        self.name.to_lowercase() == typed
            || self.aliases.iter().chain(&self.acronyms).any(|a| a.to_lowercase() == typed)
    }

    /// `kurt://concept/<ID>`, if it has an ID.
    pub fn uri(&self) -> Option<String> {
        self.uid.as_ref().map(|u| format!("kurt://concept/{u}"))
    }
}

/// What a link to a concept carries: `kurt://concept/895FM5` is `895FM5`.
fn unlink(typed: &str) -> String {
    let lower = typed.to_ascii_lowercase();
    for scheme in ["kurt://concept/", "kurt:concept/"] {
        if lower.starts_with(scheme) {
            let rest = &typed[scheme.len()..];
            let rest = rest.split(['?', '#']).next().unwrap_or_default().trim_end_matches('/');
            return percent_decode(rest);
        }
    }
    typed.to_string()
}

/// An entry of another system, if `t` is written as one: a Math 2.0 tag
/// (`RA37YDW2TY`, `m2://RA37YDW2TY`, an address on math2.tamnd.com), a
/// Wikidata item (`Q720931`, `wikidata:Q720931`, its address) or an
/// article of the English Wikipedia (its address, or `wikipedia:Title`).
fn elsewhere(t: &str) -> Option<(System, String)> {
    let lower = t.to_ascii_lowercase();
    let after = |prefix: &str| lower.starts_with(prefix).then(|| &t[prefix.len()..]);
    // Math 2.0.
    let tag = after("m2://")
        .or_else(|| after("math2:"))
        .or_else(|| after("https://math2.tamnd.com/node/"))
        .or_else(|| after("http://math2.tamnd.com/node/"))
        .or_else(|| after("math2.tamnd.com/node/"))
        .map(|rest| rest.split(['@', '#', '/', '?', '.']).next().unwrap_or_default());
    if let Some(tag) = tag {
        return ids::math2_tag(tag).map(|t| (System::Math2, t));
    }
    let b = t.as_bytes();
    let alnum = |s: &[u8]| s.iter().all(u8::is_ascii_alphanumeric);
    // A bare tag is taken for one only as Math 2.0 writes them, with a digit
    // and none of I, L, O and U, so that words of ten letters are not.
    let tag_shaped = (b.len() == ids::MATH2_LEN && alnum(b))
        || (b.len() == ids::MATH2_LEN + 1 && matches!(b[5], b'-' | b' ') && alnum(&b[..5]) && alnum(&b[6..]));
    let as_written = b.iter().any(u8::is_ascii_digit) && !b.iter().any(|c| b"IiLlOoUu".contains(c));
    if tag_shaped && as_written {
        if let Some(tag) = ids::math2_tag(t) {
            return Some((System::Math2, tag));
        }
    } else if ids::MATH2_LEGACY.contains(&t.to_ascii_uppercase().as_str()) {
        return Some((System::Math2, t.to_ascii_uppercase()));
    }
    // Wikidata.
    let item = after("wikidata:")
        .or_else(|| after("wd:"))
        .or_else(|| after("https://www.wikidata.org/wiki/"))
        .or_else(|| after("https://www.wikidata.org/entity/"))
        .or_else(|| after("https://m.wikidata.org/wiki/"))
        .or_else(|| after("www.wikidata.org/wiki/"))
        .unwrap_or(t);
    let item = item.split(['#', '?']).next().unwrap_or_default();
    if item.len() > 1
        && item.starts_with(['Q', 'q'])
        && item[1..].bytes().all(|b| b.is_ascii_digit())
        && !item[1..].starts_with('0')
    {
        return Some((System::Wikidata, item.to_ascii_uppercase()));
    }
    // Wikipedia.
    let title = after("wikipedia:")
        .or_else(|| after("enwiki:"))
        .or_else(|| after("https://en.wikipedia.org/wiki/"))
        .or_else(|| after("https://en.m.wikipedia.org/wiki/"))
        .or_else(|| after("http://en.wikipedia.org/wiki/"))
        .or_else(|| after("en.wikipedia.org/wiki/"))?;
    let title = percent_decode(title.split(['#', '?']).next().unwrap_or_default());
    let title = System::Wikipedia.key(&title);
    (!title.is_empty()).then_some((System::Wikipedia, title))
}

/// `%E2%80%93` is `–`; what is not valid UTF-8 stays as it was.
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        if b[i] == b'%'
            && let (Some(h), Some(l)) = (b.get(i + 1).and_then(|&c| hex(c)), b.get(i + 2).and_then(|&c| hex(c)))
        {
            out.push((h * 16 + l) as u8);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SourceFile;

    fn with_id(payload: &str) -> String {
        format!("{payload}{}", ids::check_char(payload).unwrap())
    }

    fn kb() -> KnowledgeBase {
        let (a, b, c, gone) = (with_id("4FQ2K"), with_id("7HD3M"), with_id("2NX8R"), with_id("5KTRW"));
        let split = with_id("6PJ4V");
        let concepts = format!(
            r#"
            [[concept]]
            id = "owf"
            uid = "{a}"
            name = "One-way function"
            kind = "primitive"
            acronyms = ["OWF"]
            summary = "Easy to compute, hard to invert."
            same_as = {{ math2 = "RA37YDW2TY", wikidata = "Q720931", wikipedia = "One-way function" }}

            [[concept]]
            id = "lwe"
            uid = "{b}"
            was = ["lwe_assumption"]
            name = "Learning with errors"
            kind = "assumption"
            acronyms = ["LWE"]
            summary = "Noisy linear equations are hard to solve."
            close_to = [{{ math2 = "TAKWH3D7R6", wikipedia = "Learning with errors", note = "The problem; this is the assumption that it is hard." }}]

            [[concept]]
            id = "prg"
            uid = "{c}"
            name = "Pseudorandom generator"
            kind = "primitive"
            summary = "Stretches a seed."
            "#
        );
        let register = format!(
            r#"
            [given]
            "{a}" = "owf"
            "{b}" = "lwe"
            "{c}" = "prg"
            "{gone}" = "prg_old"
            "{split}" = "wide"
            [[retired]]
            id = "{gone}"
            symbol = "prg_old"
            name = "Pseudo-random generator"
            date = "2027-01-02"
            reason = "duplicate"
            successors = ["{c}"]
            [[retired]]
            id = "{split}"
            symbol = "wide"
            name = "Too wide a concept"
            date = "2027-02-03"
            reason = "split"
            successors = ["{gone}", "{b}"]
            "#
        );
        KnowledgeBase::from_sources(vec![
            SourceFile { path: "kb/concepts/test.toml".into(), text: concepts },
            SourceFile { path: "kb/ids.toml".into(), text: register },
        ])
        .expect("loads")
    }

    fn found<'a>(r: &Resolution<'a>) -> (&'a str, By) {
        match r {
            Resolution::Found { concept, by } => (concept.id.as_str(), by.clone()),
            other => panic!("not found: {other:?}"),
        }
    }

    #[test]
    fn a_concept_is_found_by_whatever_names_it() {
        let kb = kb();
        let a = with_id("4FQ2K");
        assert_eq!(found(&kb.resolve("owf")), ("owf", By::Symbol));
        assert_eq!(found(&kb.resolve(&a)), ("owf", By::Id));
        assert_eq!(found(&kb.resolve(&a.to_lowercase())), ("owf", By::Id));
        assert_eq!(found(&kb.resolve(&format!("{}-{}", &a[..3], &a[3..]))), ("owf", By::Id));
        assert_eq!(found(&kb.resolve(&format!("kurt://concept/{a}"))), ("owf", By::Id));
        assert_eq!(found(&kb.resolve("kurt://concept/owf/")), ("owf", By::Symbol));
        assert_eq!(found(&kb.resolve("lwe_assumption")), ("lwe", By::Former("lwe_assumption".into())));
        assert_eq!(found(&kb.resolve("OWF")), ("owf", By::Name));
        assert_eq!(found(&kb.resolve("one-way function")), ("owf", By::Name));
        assert_eq!(found(&kb.resolve("pseudorandom")), ("prg", By::Words));
    }

    #[test]
    fn entries_of_other_systems_find_the_same_concept_or_the_near_one() {
        let kb = kb();
        let same = |system| {
            By::SameAs(
                system,
                match system {
                    System::Math2 => "RA37YDW2TY".into(),
                    System::Wikidata => "Q720931".into(),
                    System::Wikipedia => "One-way function".into(),
                },
            )
        };
        assert_eq!(found(&kb.resolve("RA37YDW2TY")), ("owf", same(System::Math2)));
        assert_eq!(found(&kb.resolve("m2://RA37YDW2TY@2026.12#statement")), ("owf", same(System::Math2)));
        assert_eq!(found(&kb.resolve("https://math2.tamnd.com/node/RA37YDW2TY/")), ("owf", same(System::Math2)));
        assert_eq!(found(&kb.resolve("ra37y-dw2ty")), ("owf", same(System::Math2)));
        assert_eq!(found(&kb.resolve("Q720931")), ("owf", same(System::Wikidata)));
        assert_eq!(found(&kb.resolve("https://www.wikidata.org/wiki/Q720931")), ("owf", same(System::Wikidata)));
        assert_eq!(
            found(&kb.resolve("https://en.wikipedia.org/wiki/One-way_function")),
            ("owf", same(System::Wikipedia))
        );
        assert_eq!(found(&kb.resolve("wikipedia:one-way function")), ("owf", same(System::Wikipedia)));
        assert_eq!(found(&kb.resolve("m2://TAKWH3D7R6")), ("lwe", By::CloseTo(System::Math2, "TAKWH3D7R6".into())));
        assert_eq!(
            found(&kb.resolve("https://en.wikipedia.org/wiki/Learning_with_errors#Hardness")),
            ("lwe", By::CloseTo(System::Wikipedia, "Learning with errors".into()))
        );
        assert_eq!(kb.resolve("Q42"), Resolution::NotHeld { system: System::Wikidata, id: "Q42".into() });
        assert_eq!(
            kb.resolve("m2://MD9THSA21A"),
            Resolution::NotHeld { system: System::Math2, id: "MD9THSA21A".into() }
        );
    }

    #[test]
    fn a_mistyped_id_is_refused_never_taken_for_its_neighbour() {
        let kb = kb();
        let a = with_id("4FQ2K");
        let mut slip = a.clone().into_bytes();
        slip[2] = if slip[2] == b'A' { b'B' } else { b'A' };
        let slip = String::from_utf8(slip).unwrap();
        match kb.resolve(&slip) {
            Resolution::BadId { error: IdError::Check, .. } => {}
            other => panic!("{other:?}"),
        }
        assert!(kb.resolve(&slip).failure(&slip).unwrap().contains("mistyped"));
        // Words that are not IDs are looked for as words.
        assert_eq!(kb.resolve("3-party"), Resolution::Unknown);
    }

    #[test]
    fn retired_and_unknown_ids_say_what_they_are() {
        let kb = kb();
        let gone = with_id("5KTRW");
        for typed in [gone.as_str(), "prg_old"] {
            match kb.resolve(typed) {
                Resolution::Retired { entry, successors } => {
                    assert_eq!(entry.symbol, "prg_old");
                    assert_eq!(successors.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["prg"]);
                    let said = kb.resolve(typed).failure(typed).unwrap();
                    assert!(said.contains("a duplicate of Pseudorandom generator"), "{said}");
                }
                other => panic!("{other:?}"),
            }
        }
        // Successors come in the order the register gives them, a retired
        // one replaced by its own.
        match kb.resolve("wide") {
            Resolution::Retired { successors, .. } => {
                assert_eq!(successors.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["prg", "lwe"]);
            }
            other => panic!("{other:?}"),
        }
        let never = with_id("9WQ7T");
        assert_eq!(kb.resolve(&never), Resolution::NotGiven { id: never.clone(), own: false });
        let own = with_id("0MV4Q");
        assert_eq!(kb.resolve(&own), Resolution::NotGiven { id: own.clone(), own: true });
    }

    #[test]
    fn links_are_read_as_written() {
        assert_eq!(percent_decode("Arthur%E2%80%93Merlin"), "Arthur–Merlin");
        assert_eq!(unlink("kurt://concept/895FM5?x=1"), "895FM5");
        assert_eq!(elsewhere("Q0"), None);
        assert_eq!(elsewhere("complexity"), None, "a word of ten letters with I, L and O in it");
    }
}
