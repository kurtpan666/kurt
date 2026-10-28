//! Concepts: the named entities of the knowledge base and their metadata.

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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Concept {
    pub id: String,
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
