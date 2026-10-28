//! The paper record and how records from different sources are merged.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::normalize::{self, title_key};

/// A paper as known to the corpus.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Paper {
    /// Stable identifier: `eprint:YYYY/NNN`, `arxiv:ID`, `doi:...`, or
    /// `url:<hash>` / `title:<hash>` when nothing better is known.
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub authors: Vec<String>,
    #[serde(default, rename = "abstract", skip_serializing_if = "String::is_empty")]
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pdf_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eprint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arxiv: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doi: Option<String>,
    /// `YYYY-MM-DD` or `YYYY`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub venue: Option<String>,
    /// Tags given by the source.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Where the record came from ("news.snark.express", "kb", a feed URL).
    #[serde(default)]
    pub sources: Vec<String>,
    /// Bibliography key when the paper is cited by the knowledge base.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kb_ref: Option<String>,
    /// The paper's id on SNARK Express.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snark_express_id: Option<u64>,
    /// Net votes on SNARK Express.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub votes: Option<i64>,
    /// Typed relations to other papers recorded on SNARK Express ("breaks",
    /// "fixes", "improves", "implements", "supersedes").
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relations: Vec<Relation>,
    /// Kinds of relations pointing at this paper (e.g. `breaks` when another
    /// paper breaks it), as listed by SNARK Express.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub incoming: Vec<String>,
    /// Knowledge-base concepts the paper is about (computed).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub topics: Vec<String>,
    /// Coarse research areas (computed).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub areas: Vec<String>,
}

/// A relation between two papers as recorded on SNARK Express.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Relation {
    pub kind: String,
    /// `out`: this paper `kind`s the other; `in`: the other `kind`s this one.
    pub direction: String,
    pub other_title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other_snark_express_id: Option<u64>,
    /// The link offered as evidence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl Relation {
    /// "broken by X", "fixes X", ...
    pub fn describe(&self) -> String {
        if self.direction == "in" {
            let verb = match self.kind.as_str() {
                "breaks" => "broken by",
                "fixes" => "fixed by",
                "improves" => "improved by",
                "implements" => "implemented by",
                "supersedes" => "superseded by",
                k => k,
            };
            format!("{verb} {}", self.other_title)
        } else {
            format!("{} {}", self.kind, self.other_title)
        }
    }
}

fn short_hash(s: &str) -> String {
    let digest = Sha256::digest(s.as_bytes());
    hex::encode(&digest[..8])
}

impl Paper {
    /// Fills derived fields: identifiers found in links and text, PDF and
    /// page links, the stable id, and cleaned-up text.
    pub fn finish(mut self) -> Paper {
        self.title = normalize::plain_text(&self.title);
        self.summary = normalize::plain_text(&self.summary);
        self.authors = self.authors.iter().map(|a| normalize::plain_text(a)).filter(|a| !a.is_empty()).collect();
        dedup(&mut self.authors);
        self.tags = self.tags.iter().map(|t| normalize::plain_text(t)).filter(|t| !t.is_empty()).collect();
        dedup(&mut self.tags);
        let links: Vec<String> = self.url.iter().chain(self.pdf_url.iter()).cloned().collect();
        if self.eprint.is_none() {
            self.eprint = links.iter().find_map(|l| normalize::eprint_from_url(l));
        }
        if self.arxiv.is_none() {
            self.arxiv = links.iter().find_map(|l| normalize::arxiv_from_url(l));
        }
        if self.eprint.is_none() {
            self.eprint = normalize::eprint_from_text(&self.summary);
        }
        if self.doi.is_none() {
            self.doi = links.iter().find_map(|l| l.contains("doi.org/").then(|| normalize::doi_from_text(l)).flatten());
        }
        if let Some(e) = &self.eprint {
            self.pdf_url.get_or_insert_with(|| normalize::eprint_pdf(e));
            self.url.get_or_insert_with(|| normalize::eprint_page(e));
        }
        if let Some(a) = &self.arxiv {
            self.pdf_url.get_or_insert_with(|| normalize::arxiv_pdf(a));
            self.url.get_or_insert_with(|| normalize::arxiv_page(a));
        }
        if self.pdf_url.is_none()
            && let Some(u) = &self.url
            && u.to_ascii_lowercase().split(['?', '#']).next().is_some_and(|p| p.ends_with(".pdf"))
        {
            self.pdf_url = Some(u.clone());
        }
        if self.id.is_empty() || self.id.starts_with("url:") || self.id.starts_with("title:") {
            self.id = self.canonical_id();
        }
        self
    }

    fn canonical_id(&self) -> String {
        if let Some(e) = &self.eprint {
            format!("eprint:{e}")
        } else if let Some(a) = &self.arxiv {
            format!("arxiv:{a}")
        } else if let Some(d) = &self.doi {
            format!("doi:{}", d.to_ascii_lowercase())
        } else if let Some(u) = &self.url {
            format!("url:{}", short_hash(u.trim_end_matches('/')))
        } else {
            format!("title:{}", short_hash(&title_key(&self.title)))
        }
    }

    pub fn year(&self) -> Option<u16> {
        self.date.as_deref().and_then(normalize::year_of)
    }

    /// Merges a record of the same paper from another source: missing
    /// fields are filled in, longer abstracts and author lists win.
    pub fn absorb(&mut self, other: Paper) {
        if self.title.is_empty() || (looks_placeholder(&self.title) && !looks_placeholder(&other.title)) {
            self.title = other.title;
        }
        if other.authors.len() > self.authors.len() {
            self.authors = other.authors;
        }
        if other.summary.len() > self.summary.len() {
            self.summary = other.summary;
        }
        fill(&mut self.url, other.url);
        fill(&mut self.pdf_url, other.pdf_url);
        fill(&mut self.eprint, other.eprint);
        fill(&mut self.arxiv, other.arxiv);
        fill(&mut self.doi, other.doi);
        fill(&mut self.venue, other.venue);
        fill(&mut self.kb_ref, other.kb_ref);
        if other.snark_express_id.is_some() {
            self.snark_express_id = other.snark_express_id;
            self.votes = other.votes;
            self.incoming = other.incoming;
        }
        if !other.relations.is_empty() {
            self.relations = other.relations;
        }
        match (&self.date, &other.date) {
            (None, Some(_)) => self.date = other.date,
            (Some(a), Some(b)) if a.len() < b.len() && b.starts_with(a.as_str()) => self.date = other.date,
            _ => {}
        }
        for t in other.tags {
            if !self.tags.contains(&t) {
                self.tags.push(t);
            }
        }
        for s in other.sources {
            if !self.sources.contains(&s) {
                self.sources.push(s);
            }
        }
        if self.id.starts_with("url:") || self.id.starts_with("title:") {
            self.id = self.canonical_id();
        }
    }
}

/// Titles some sources use when they only have a link ("ePrint 2024/123").
pub fn looks_placeholder(title: &str) -> bool {
    let t = title.trim().to_ascii_lowercase();
    t.is_empty()
        || t.starts_with("eprint ")
        || t.starts_with("arxiv ")
        || t.starts_with("arxiv:")
        || ["pdf", "[pdf]", "link", "paper", "abstract", "eprint", "arxiv", "here"].contains(&t.as_str())
}

fn fill(slot: &mut Option<String>, value: Option<String>) {
    if slot.is_none() {
        *slot = value;
    }
}

fn dedup(v: &mut Vec<String>) {
    let mut seen = std::collections::HashSet::new();
    v.retain(|x| seen.insert(x.to_lowercase()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derives_identifiers_and_links() {
        let p = Paper {
            title: "<b>Groth16</b> revisited".into(),
            url: Some("https://eprint.iacr.org/2016/260".into()),
            ..Paper::default()
        }
        .finish();
        assert_eq!(p.id, "eprint:2016/260");
        assert_eq!(p.title, "Groth16 revisited");
        assert_eq!(p.pdf_url.as_deref(), Some("https://eprint.iacr.org/2016/260.pdf"));

        let q = Paper { title: "A".into(), url: Some("https://arxiv.org/pdf/2401.00001v2".into()), ..Paper::default() }
            .finish();
        assert_eq!(q.id, "arxiv:2401.00001");
        assert_eq!(q.url.as_deref(), Some("https://arxiv.org/pdf/2401.00001v2"));

        let r = Paper { title: "Untitled note".into(), ..Paper::default() }.finish();
        assert!(r.id.starts_with("title:"));
    }

    #[test]
    fn absorbs_richer_records() {
        let mut a = Paper { id: "eprint:2016/260".into(), title: "ePrint 2016/260".into(), ..Paper::default() };
        let b = Paper {
            id: "eprint:2016/260".into(),
            title: "On the Size of Pairing-based Non-interactive Arguments".into(),
            authors: vec!["Jens Groth".into()],
            summary: "We give a pairing-based NIZK argument.".into(),
            date: Some("2016-03-04".into()),
            sources: vec!["feed".into()],
            ..Paper::default()
        };
        a.absorb(b);
        assert_eq!(a.title, "On the Size of Pairing-based Non-interactive Arguments");
        assert_eq!(a.authors, vec!["Jens Groth"]);
        assert_eq!(a.date.as_deref(), Some("2016-03-04"));
        assert_eq!(a.sources, vec!["feed"]);
    }
}
