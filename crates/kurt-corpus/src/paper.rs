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
    /// The BibTeX entry the source gave for the paper.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bibtex: Option<String>,
    /// The paper's id on SNARK Express.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snark_express_id: Option<u64>,
    /// When it was submitted to SNARK Express (RFC 3339, UTC).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<String>,
    /// Net votes on SNARK Express.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub votes: Option<i64>,
    /// Comments on SNARK Express, and when the latest was written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comments: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_comment: Option<String>,
    /// Typed relations to other papers recorded on SNARK Express ("breaks",
    /// "fixes", "improves", "implements", "supersedes").
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relations: Vec<Relation>,
    /// Kinds of relations pointing at this paper (e.g. `breaks` when another
    /// paper breaks it), as listed by SNARK Express.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub incoming: Vec<String>,
    /// What those relations mean for a reader (computed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standing: Option<Standing>,
    /// Knowledge-base concepts the paper is about (computed).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub topics: Vec<String>,
    /// Coarse research areas (computed).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub areas: Vec<String>,
}

/// What was recorded about a paper by others.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    /// Another paper breaks it, and nobody has recorded a fix or a successor.
    Broken,
    /// Another paper breaks it, and a later one fixes or supersedes it.
    Repaired,
    /// A newer version or scheme takes its place.
    Superseded,
}

/// A relation between two papers as recorded on SNARK Express.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Relation {
    pub kind: String,
    /// `out`: this paper `kind`s the other; `in`: the other `kind`s this one.
    pub direction: String,
    pub other_title: String,
    /// The other paper's id in this corpus (computed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other_snark_express_id: Option<u64>,
    /// The link offered as evidence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Who recorded it, and when.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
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
    /// What was reported about this paper itself, in words ("broken by X").
    pub fn reported(&self) -> Vec<String> {
        self.relations
            .iter()
            .filter(|r| r.direction == "in" && matches!(r.kind.as_str(), "breaks" | "fixes" | "supersedes"))
            .map(Relation::describe)
            .collect()
    }

    /// Fills derived fields: identifiers found in links and text, PDF and
    /// page links, the stable id, and cleaned-up text.
    pub fn finish(mut self) -> Paper {
        self.title = normalize::plain_text(&self.title);
        self.summary = normalize::plain_paragraphs(&self.summary);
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
            // Two notes may share a short title, but hardly an author too.
            let by = self.surname().unwrap_or_default();
            format!("title:{}", short_hash(&format!("{}|{by}", title_key(&self.title))))
        }
    }

    /// The first author's surname, normalized for comparison.
    pub fn surname(&self) -> Option<String> {
        self.authors.first().and_then(|a| a.split_whitespace().last()).map(title_key)
    }

    /// Whether two records that look alike carry identifiers that tell them
    /// apart: a conference version and its full version share a title, but
    /// not an ePrint number.
    pub fn conflicts_with(&self, other: &Paper) -> bool {
        fn differ<T: PartialEq>(a: &Option<T>, b: &Option<T>) -> bool {
            matches!((a, b), (Some(a), Some(b)) if a != b)
        }
        differ(&self.snark_express_id, &other.snark_express_id) || differ(&self.eprint, &other.eprint)
    }

    pub fn year(&self) -> Option<u16> {
        self.date.as_deref().and_then(normalize::year_of)
    }

    /// What the recorded relations mean: whether the paper stands.
    pub fn standing(&self) -> Option<Standing> {
        let has = |kind: &str| {
            self.incoming.iter().any(|k| k == kind)
                || self.relations.iter().any(|r| r.direction == "in" && r.kind == kind)
        };
        match (has("breaks"), has("fixes") || has("supersedes")) {
            (true, false) => Some(Standing::Broken),
            (true, true) => Some(Standing::Repaired),
            (false, _) if has("supersedes") => Some(Standing::Superseded),
            _ => None,
        }
    }

    /// Merges a record of the same paper from another source: missing
    /// fields are filled in, longer abstracts and author lists win, and a
    /// year becomes a full date.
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
        fill(&mut self.venue, other.venue);
        refine(&mut self.date, other.date);
        fill(&mut self.bibtex, other.bibtex);
        // SNARK Express files its papers in a taxonomy of its own; the
        // categories of other sources stay out of it.
        if self.added.is_none() {
            for t in other.tags {
                if !self.tags.contains(&t) {
                    self.tags.push(t);
                }
            }
        }
        if self.snark_express_id.is_none() {
            self.snark_express_id = other.snark_express_id;
        }
        self.join(other.url, other.pdf_url, other.kb_ref, other.sources);
        fill(&mut self.eprint, other.eprint);
        fill(&mut self.arxiv, other.arxiv);
        fill(&mut self.doi, other.doi);
        if self.id.starts_with("url:") || self.id.starts_with("title:") {
            self.id = self.canonical_id();
        }
    }

    /// Takes over the record SNARK Express has of the paper now, in place of
    /// what it said before: the site is where the record is edited, so a
    /// corrected title or a withdrawn relation must not linger here. A paper
    /// of the knowledge base's bibliography keeps the title, the authors and
    /// the venue it is cited with.
    pub fn follow(&mut self, site: Paper) {
        self.snark_express_id = site.snark_express_id;
        self.added = site.added;
        self.votes = site.votes;
        self.comments = site.comments;
        self.last_comment = site.last_comment;
        self.incoming = site.incoming;
        self.relations = site.relations;
        self.tags = site.tags;
        fresh(&mut self.summary, site.summary);
        self.bibtex = site.bibtex.or(self.bibtex.take());
        if self.kb_ref.is_some() {
            if self.venue.as_deref().is_none_or(crate::browse::is_archive) {
                self.venue = site.venue.or(self.venue.take());
            }
            refine(&mut self.date, site.date);
            fill(&mut self.eprint, site.eprint);
            fill(&mut self.arxiv, site.arxiv);
            fill(&mut self.doi, site.doi);
            self.join(site.url, site.pdf_url, None, site.sources);
            return;
        }
        fresh(&mut self.title, site.title);
        if !site.authors.is_empty() {
            self.authors = site.authors;
        }
        self.venue = site.venue.or(self.venue.take());
        self.date = site.date.or(self.date.take());
        self.eprint = site.eprint.or(self.eprint.take());
        self.arxiv = site.arxiv.or(self.arxiv.take());
        self.doi = site.doi.or(self.doi.take());
        if site.url.is_some() {
            self.url = site.url;
            self.pdf_url = site.pdf_url;
        }
        self.join(None, None, None, site.sources);
        self.id = self.canonical_id();
    }

    fn join(&mut self, url: Option<String>, pdf: Option<String>, kb_ref: Option<String>, sources: Vec<String>) {
        fill(&mut self.url, url);
        fill(&mut self.pdf_url, pdf);
        fill(&mut self.kb_ref, kb_ref);
        for s in sources {
            if !self.sources.contains(&s) {
                self.sources.push(s);
            }
        }
    }

    /// Forgets what `source` said about the paper, which it no longer lists.
    pub fn delisted(&mut self, source: &str) {
        self.sources.retain(|s| s != source);
        self.snark_express_id = None;
        self.added = None;
        self.votes = None;
        self.comments = None;
        self.last_comment = None;
        self.incoming.clear();
        self.relations.clear();
        self.standing = None;
        self.tags.clear();
    }
}

/// A site's new text for a field, unless it has none.
fn fresh(slot: &mut String, value: String) {
    if !value.is_empty() && !looks_placeholder(&value) {
        *slot = value;
    }
}

/// A year becomes a full date of the same year.
fn refine(slot: &mut Option<String>, value: Option<String>) {
    match (&slot, &value) {
        (None, Some(_)) => *slot = value,
        (Some(a), Some(b)) if a.len() < b.len() && b.starts_with(a.as_str()) => *slot = value,
        _ => {}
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

    /// SNARK Express is where its records are edited: a retracted relation
    /// or a corrected title must not linger.
    #[test]
    fn snark_express_replaces_what_it_said() {
        let rel = |kind: &str| Relation {
            kind: kind.into(),
            direction: "in".into(),
            other_title: "An attack".into(),
            other_snark_express_id: Some(9),
            ..Relation::default()
        };
        let mut a = Paper {
            id: "eprint:2020/001".into(),
            title: "A Tpyo in the Title of a Scheme".into(),
            snark_express_id: Some(12),
            tags: vec!["snark".into(), "mislabelled".into()],
            venue: Some("CRYPTO 2020".into()),
            incoming: vec!["breaks".into()],
            relations: vec![rel("breaks")],
            ..Paper::default()
        };
        assert_eq!(a.standing(), Some(Standing::Broken));
        a.incoming = vec!["breaks".into(), "fixes".into()];
        assert_eq!(a.standing(), Some(Standing::Repaired));
        a.follow(Paper {
            title: "A Typo in the Title of a Scheme".into(),
            snark_express_id: Some(12),
            added: Some("2025-01-01T00:00:00Z".into()),
            eprint: Some("2020/010".into()),
            tags: vec!["snark".into()],
            venue: Some("EUROCRYPT 2021".into()),
            votes: Some(3),
            ..Paper::default()
        });
        assert_eq!(a.id, "eprint:2020/010", "the link was corrected on the site");
        assert_eq!(a.title, "A Typo in the Title of a Scheme");
        assert_eq!(a.tags, vec!["snark"]);
        assert_eq!(a.venue.as_deref(), Some("EUROCRYPT 2021"));
        assert!(a.relations.is_empty() && a.standing().is_none());
        // Another source's tags do not mix with the site's taxonomy.
        a.absorb(Paper { tags: vec!["cs.CR".into()], ..Paper::default() });
        assert_eq!(a.tags, vec!["snark"]);
        a.incoming = vec!["supersedes".into()];
        assert_eq!(a.standing(), Some(Standing::Superseded));
    }

    /// The bibliography cites a paper as published; the site may know it as
    /// a preprint of another year.
    #[test]
    fn the_bibliography_keeps_its_citation() {
        let mut a = Paper {
            id: "eprint:2019/953".into(),
            title: "PLONK".into(),
            kb_ref: Some("GWC19".into()),
            eprint: Some("2019/953".into()),
            date: Some("2019".into()),
            venue: Some("IACR Cryptology ePrint Archive".into()),
            sources: vec!["kb".into()],
            ..Paper::default()
        };
        a.follow(Paper {
            title: "PLONK: a long title".into(),
            snark_express_id: Some(3),
            eprint: Some("2019/953".into()),
            date: Some("2019-08-23".into()),
            venue: Some("SBC 2020".into()),
            sources: vec!["news.snark.express".into()],
            ..Paper::default()
        });
        assert_eq!(a.title, "PLONK");
        assert_eq!(a.date.as_deref(), Some("2019-08-23"));
        assert_eq!(a.venue.as_deref(), Some("SBC 2020"), "an archive is not a venue");
        assert_eq!(a.sources, vec!["kb", "news.snark.express"]);
        a.delisted("news.snark.express");
        assert_eq!((a.sources.len(), a.snark_express_id), (1, None));
    }

    /// An attack paper is not itself broken.
    #[test]
    fn breaking_is_not_being_broken() {
        let attack = Paper {
            relations: vec![Relation { kind: "breaks".into(), direction: "out".into(), ..Relation::default() }],
            ..Paper::default()
        };
        assert_eq!(attack.standing(), None);
    }
}
