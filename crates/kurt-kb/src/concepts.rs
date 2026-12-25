//! Concepts: the named entities of the knowledge base and their metadata.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Primitive,
    Assumption,
    Model,
    Notion,
    Class,
    World,
    Problem,
    Construction,
    Technique,
    Question,
    Barrier,
    Protocol,
    Tool,
}

impl Kind {
    pub const ALL: [Kind; 13] = [
        Kind::Primitive,
        Kind::Assumption,
        Kind::Model,
        Kind::Notion,
        Kind::Class,
        Kind::World,
        Kind::Problem,
        Kind::Construction,
        Kind::Technique,
        Kind::Question,
        Kind::Barrier,
        Kind::Protocol,
        Kind::Tool,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Primitive => "primitive",
            Kind::Assumption => "assumption",
            Kind::Model => "model",
            Kind::Notion => "notion",
            Kind::Class => "class",
            Kind::World => "world",
            Kind::Problem => "problem",
            Kind::Construction => "construction",
            Kind::Technique => "technique",
            Kind::Question => "question",
            Kind::Barrier => "barrier",
            Kind::Protocol => "protocol",
            Kind::Tool => "tool",
        }
    }
}

/// `{ base = "pke", notion = "ind_cca2" }`: this primitive is `base` with the
/// stronger security notion `notion`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refines {
    pub base: String,
    pub notion: String,
}

/// Another system that names concepts: `same_as` and `close_to` say where a
/// concept is found there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum System {
    /// Math 2.0 (math2.tamnd.com), by its tags: `RA37YDW2TY`.
    Math2,
    /// Wikidata, by its items: `Q720931`.
    Wikidata,
    /// The English Wikipedia, by the titles of its articles: `One-way function`.
    Wikipedia,
}

impl System {
    pub const ALL: [System; 3] = [System::Math2, System::Wikidata, System::Wikipedia];

    pub fn as_str(self) -> &'static str {
        match self {
            System::Math2 => "math2",
            System::Wikidata => "wikidata",
            System::Wikipedia => "wikipedia",
        }
    }

    /// Its name, as people write it.
    pub fn name(self) -> &'static str {
        match self {
            System::Math2 => "Math 2.0",
            System::Wikidata => "Wikidata",
            System::Wikipedia => "Wikipedia",
        }
    }

    /// An entry as people write it: `Math 2.0 RA37YDW2TY`, `Wikipedia
    /// "One-way function"`.
    pub fn label(self, id: &str) -> String {
        match self {
            System::Wikipedia => format!("{} \"{id}\"", self.name()),
            _ => format!("{} {id}", self.name()),
        }
    }

    /// Whether `id` is written as this system writes its identifiers.
    pub fn is_valid(self, id: &str) -> bool {
        match self {
            System::Math2 => crate::ids::is_math2_tag(id),
            System::Wikidata => {
                id.len() > 1
                    && id.starts_with('Q')
                    && !id[1..].starts_with('0')
                    && id[1..].bytes().all(|b| b.is_ascii_digit())
            }
            System::Wikipedia => {
                !id.is_empty()
                    && id.trim() == id
                    && !id.contains(['_', '#', '|', '[', ']', '{', '}', '<', '>'])
                    && !id.starts_with(char::is_lowercase)
            }
        }
    }

    /// What `id` is looked up by: Math 2.0 tags and Wikidata items in upper
    /// case, Wikipedia titles with spaces for underscores and a capital first
    /// letter, as Wikipedia reads them.
    pub fn key(self, id: &str) -> String {
        let id = id.trim();
        match self {
            System::Math2 => crate::ids::math2_tag(id).unwrap_or_else(|| id.to_ascii_uppercase()),
            System::Wikidata => id.to_ascii_uppercase(),
            System::Wikipedia => {
                let t = id.replace('_', " ");
                let t = t.trim();
                let mut cs = t.chars();
                cs.next().map(|c| c.to_uppercase().chain(cs).collect()).unwrap_or_default()
            }
        }
    }

    /// The page of `id` there.
    pub fn url(self, id: &str) -> String {
        match self {
            System::Math2 => format!("https://math2.tamnd.com/node/{id}/"),
            System::Wikidata => format!("https://www.wikidata.org/wiki/{id}"),
            System::Wikipedia => format!("https://en.wikipedia.org/wiki/{}", wiki_path(id)),
        }
    }
}

/// A Wikipedia title as its address writes it: `Learning_with_errors`.
fn wiki_path(title: &str) -> String {
    let mut out = String::new();
    for c in title.chars() {
        match c {
            ' ' => out.push('_'),
            c if c.is_ascii_alphanumeric() || "-._~()',!*:/".contains(c) => out.push(c),
            c => {
                let mut buf = [0; 4];
                for b in c.encode_utf8(&mut buf).bytes() {
                    out.push_str(&format!("%{b:02X}"));
                }
            }
        }
    }
    out
}

/// An entry of another system that is near a concept but not the same, such
/// as the problem a hardness assumption is about, and how it differs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Near {
    /// The entry in each system that has it.
    #[serde(flatten)]
    pub ids: BTreeMap<System, String>,
    /// How it differs: "The problem; this is the assumption that it is hard."
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Concept {
    pub id: String,
    /// The concept's permanent ID, such as `895FM5` (see [`crate::ids`]):
    /// given once, never changed, never given again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uid: Option<String>,
    /// Symbols it went by before its `id` was changed, still understood.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub was: Vec<String>,
    pub name: String,
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub world: Option<String>,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub acronyms: Vec<String>,
    pub summary: String,
    #[serde(default)]
    pub refs: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loss: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refines: Option<Refines>,
    /// The same concept in other systems: one entry in each at most, and no
    /// entry for two concepts.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub same_as: BTreeMap<System, String>,
    /// Entries of other systems near it but not the same.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub close_to: Vec<Near>,
    /// File the concept was read from.
    #[serde(default)]
    pub source: String,
}

#[derive(Deserialize)]
pub(crate) struct ConceptFile {
    #[serde(default)]
    pub concept: Vec<Concept>,
}

/// Tags become symbols in Kurt Logic: `post-quantum` is `post_quantum`.
pub fn tag_symbol(tag: &str) -> String {
    tag.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect()
}
