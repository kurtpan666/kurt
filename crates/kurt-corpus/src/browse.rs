//! Looking through the corpus: search, filters, the orders SNARK Express
//! offers, what each filter would leave, and open problems.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;

use chrono::{DateTime, Utc};
use kurt_kb::KnowledgeBase;
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::normalize;
use crate::paper::{Paper, Standing};
use crate::search::{self, Query};
use crate::snarkexpress::{Concern, Tag};
use crate::topics;
use crate::{Corpus, Count};

/// How a list is ordered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Sort {
    /// The best match first; without a query, the newest.
    #[default]
    Relevance,
    /// By date of publication.
    Newest,
    Oldest,
    /// Votes over age, as SNARK Express ranks its front page.
    Hot,
    /// By date of submission to SNARK Express.
    Added,
    /// Papers with comments, the latest comment first.
    Active,
    /// By votes.
    Top,
}

/// Which papers to show, beyond the other filters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Show {
    /// Broken by another paper, with no fix or successor on record.
    Broken,
    Repaired,
    Superseded,
    /// With comments on SNARK Express, or without.
    Discussed,
    Undiscussed,
    /// With a question or a doubt nobody has answered.
    Questioned,
    /// Cited by Kurt's knowledge base.
    Bibliography,
    /// Among the papers at hand, see [`SearchQuery::here`].
    Here,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct SearchQuery {
    #[serde(default)]
    pub q: String,
    #[serde(default)]
    pub area: Option<String>,
    #[serde(default)]
    pub topic: Option<String>,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
    /// A SNARK Express tag, by any of its names; papers filed under a
    /// narrower tag count.
    #[serde(default)]
    pub tag: Option<String>,
    /// A venue ("CRYPTO 2025") or a series of them ("CRYPTO").
    #[serde(default)]
    pub venue: Option<String>,
    #[serde(default)]
    pub show: Option<Show>,
    #[serde(default)]
    pub year_from: Option<u16>,
    #[serde(default)]
    pub year_to: Option<u16>,
    #[serde(default)]
    pub sort: Sort,
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub offset: Option<usize>,
    /// Also count what each filter would leave.
    #[serde(default)]
    pub facets: bool,
    /// `q` is a question: what it is about counts, and not how it asks.
    #[serde(default)]
    pub question: bool,
    /// The papers whose PDF is at hand, by id, for [`Show::Here`].
    #[serde(skip)]
    pub here: HashSet<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Hit {
    pub paper: Paper,
    pub score: f64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub snippet: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub matched: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct SearchResults {
    pub total: usize,
    pub hits: Vec<Hit>,
    /// Concepts recognized in the query, used to expand it.
    pub concepts: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub facets: Option<Facets>,
}

/// A tag with the papers under it.
#[derive(Clone, Debug, Serialize)]
pub struct TagCount {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub parents: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    pub count: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct VenueCount {
    pub name: String,
    pub series: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub year: Option<u16>,
    pub count: usize,
}

/// For every filter, what choosing each value would leave, given the other
/// filters.
#[derive(Clone, Debug, Serialize)]
pub struct Facets {
    pub tags: Vec<TagCount>,
    pub venues: Vec<VenueCount>,
    pub years: Vec<Count>,
    pub show: Vec<Count>,
}

/// A question or a doubt nobody has answered, and the paper it is about.
#[derive(Clone, Debug, Serialize)]
pub struct OpenConcern {
    pub concern: Concern,
    pub paper: Paper,
}

/// Where something is known to be wrong or unclear, and nobody has closed it
/// yet.
#[derive(Clone, Debug, Serialize)]
pub struct OpenProblems {
    pub broken: Vec<Paper>,
    pub concerns: Vec<OpenConcern>,
}

static YEARED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(.*?)[\s,'’]*\b((?:19|20)\d{2})\b.*$").expect("valid regex"));

/// "ePrint 2019/550", "Cryptology ePrint Archive, Paper 2019/550".
static EPRINT_NUMBER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)eprint[^\n]{0,40}?\b((?:19|20)\d{2})/(\d{1,5})\b").expect("valid regex"));

/// "CRYPTO 2025" → ("CRYPTO", 2025). Preprint archives are not venues.
pub fn venue_parts(venue: &str) -> Option<(String, Option<u16>)> {
    let v = venue.trim();
    if v.is_empty() || is_archive(v) {
        return None;
    }
    Some(match YEARED.captures(v) {
        Some(c) if !c[1].trim().is_empty() => (c[1].trim().to_string(), c[2].parse().ok()),
        _ => (v.to_string(), None),
    })
}

/// The venue in what a site says of a publication: "Published by the IACR in
/// CRYPTO 2026", as ePrint puts it, is "CRYPTO 2026".
pub fn venue_named(said: &str) -> Option<String> {
    const INTRODUCED: [&str; 8] = [
        "published by the iacr in ",
        "a minor revision of an iacr publication in ",
        "a major revision of an iacr publication in ",
        "published elsewhere.",
        "minor revision.",
        "major revision.",
        "published in ",
        "to appear in ",
    ];
    let mut v = said.trim();
    for intro in INTRODUCED {
        if v.get(..intro.len()).is_some_and(|start| start.eq_ignore_ascii_case(intro)) {
            v = v[intro.len()..].trim_start();
        }
    }
    let nowhere = ["preprint", "unknown", "unknown where it was published", "unknown status"];
    let plain = v.trim_end_matches('.').to_lowercase();
    (!plain.is_empty() && !nowhere.contains(&plain.as_str())).then(|| v.to_string())
}

/// What the names of one venue have in common: "ACM CCS 2026" and "CCS 2026"
/// are the same conference, and so are "Usenix Security" and "USENIX
/// Security". First the series, then what tells its editions apart.
fn venue_key(venue: &str) -> Option<(String, String)> {
    let (series, _) = venue_parts(venue)?;
    let edition = venue.trim()[series.len()..].trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    let mut series = series.to_lowercase();
    // A society in front of an acronym adds nothing to it.
    for society in ["acm ", "ieee ", "iacr "] {
        if let Some(acronym) = series.strip_prefix(society).filter(|a| a.len() <= 9 && !a.contains(' ')) {
            series = acronym.to_string();
        }
    }
    let series = match series.as_str() {
        "sp" | "oakland" | "ieee symposium on security and privacy" | "ieee security and privacy" => "s&p".to_string(),
        "eurosp" => "euros&p".to_string(),
        "usenix security symposium" => "usenix security".to_string(),
        _ => series,
    };
    Some((series, edition))
}

/// Whether a "venue" only says that the paper is a preprint.
pub fn is_archive(venue: &str) -> bool {
    let v = venue.to_lowercase();
    v.contains("eprint archive") || v.contains("arxiv") || v == "eprint" || v == "iacr eprint"
}

/// The tag taxonomy of a corpus, ready to look things up in.
#[derive(Clone, Debug, Default)]
pub struct Taxonomy {
    /// Every name, alias and full name (lower case) with its tag.
    names: HashMap<String, usize>,
    /// For each tag, the names of it and of everything below it.
    below: Vec<HashSet<String>>,
}

impl Taxonomy {
    pub fn new(tags: &[Tag]) -> Taxonomy {
        let mut names: HashMap<String, usize> = HashMap::new();
        for (i, t) in tags.iter().enumerate() {
            names.insert(t.name.to_lowercase(), i);
        }
        for (i, t) in tags.iter().enumerate() {
            for a in t.aliases.iter().chain(t.label.iter()) {
                names.entry(a.to_lowercase()).or_insert(i);
            }
        }
        let mut children: Vec<Vec<usize>> = vec![Vec::new(); tags.len()];
        for (i, t) in tags.iter().enumerate() {
            for p in &t.parents {
                if let Some(&j) = names.get(&p.to_lowercase()) {
                    children[j].push(i);
                }
            }
        }
        let below = (0..tags.len())
            .map(|i| {
                let mut seen = HashSet::from([i]);
                let mut queue = vec![i];
                while let Some(j) = queue.pop() {
                    queue.extend(children[j].iter().filter(|k| seen.insert(**k)));
                }
                seen.into_iter().map(|j| tags[j].name.clone()).collect()
            })
            .collect();
        Taxonomy { names, below }
    }

    /// The tag a name refers to.
    pub fn resolve(&self, name: &str) -> Option<usize> {
        self.names.get(&name.trim().to_lowercase()).copied()
    }

    /// Whether any of `tags` is `name` or below it.
    pub fn covers(&self, name: &str, tags: &[String]) -> bool {
        match self.resolve(name) {
            Some(i) => tags.iter().any(|t| self.below[i].contains(t)),
            None => tags.iter().any(|t| t.eq_ignore_ascii_case(name.trim())),
        }
    }
}

/// Which filter a facet leaves out.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Except {
    Nothing,
    Tag,
    Venue,
    Years,
    Show,
}

/// Votes over age, with the constants of the site's front page. Papers that
/// are not on SNARK Express come last.
fn hotness(p: &Paper, now: DateTime<Utc>) -> f64 {
    let Some(at) = p.added.as_deref().and_then(|a| DateTime::parse_from_rfc3339(a).ok()) else { return f64::MIN };
    let hours = (now - at.with_timezone(&Utc)).num_minutes().max(0) as f64 / 60.0;
    (p.votes.unwrap_or(0) as f64 + 1.0) / (hours + 2.0).powf(1.8)
}

impl Corpus {
    fn shows(&self, p: &Paper, show: Show, q: &SearchQuery) -> bool {
        match show {
            Show::Broken => p.standing == Some(Standing::Broken),
            Show::Repaired => p.standing == Some(Standing::Repaired),
            Show::Superseded => p.standing == Some(Standing::Superseded),
            Show::Discussed => p.comments.is_some_and(|n| n > 0),
            Show::Undiscussed => p.comments == Some(0),
            Show::Questioned => p.snark_express_id.is_some_and(|id| self.concerns.iter().any(|c| c.paper == id)),
            Show::Bibliography => p.kb_ref.is_some(),
            Show::Here => q.here.contains(&p.id),
        }
    }

    fn passes(&self, p: &Paper, q: &SearchQuery, except: Except) -> bool {
        if let Some(a) = &q.area
            && !p.areas.iter().any(|x| x == a)
        {
            return false;
        }
        if let Some(t) = &q.topic
            && !p.topics.iter().any(|x| x == t)
        {
            return false;
        }
        if let Some(s) = &q.source
            && !p.sources.iter().any(|x| x == s || x.starts_with(&format!("{s}:")))
        {
            return false;
        }
        if let Some(a) = &q.author {
            let a = search::folded(a);
            if !p.authors.iter().any(|x| search::folded(x).contains(&a)) {
                return false;
            }
        }
        if except != Except::Tag
            && let Some(t) = &q.tag
            && !self.taxonomy.covers(t, &p.tags)
        {
            return false;
        }
        if except != Except::Venue
            && let Some(v) = &q.venue
        {
            let wanted = venue_key(v);
            let matches = p.venue.as_deref().and_then(venue_key).is_some_and(|(series, edition)| {
                wanted.as_ref().is_some_and(|w| w.0 == series && (w.1.is_empty() || w.1 == edition))
            });
            if !matches {
                return false;
            }
        }
        if except != Except::Show
            && let Some(s) = q.show
            && !self.shows(p, s, q)
        {
            return false;
        }
        if except != Except::Years {
            let y = p.year();
            if let Some(from) = q.year_from
                && y.is_none_or(|y| y < from)
            {
                return false;
            }
            if let Some(to) = q.year_to
                && y.is_none_or(|y| y > to)
            {
                return false;
            }
        }
        // The Active order is a list of discussions.
        q.sort != Sort::Active || p.last_comment.is_some()
    }

    pub fn search(&self, kb: Option<&KnowledgeBase>, q: &SearchQuery) -> SearchResults {
        // A pasted link or number names one paper.
        if let Some(p) = self.resolve(&q.q) {
            let hit = Hit { paper: p.clone(), score: 1.0, snippet: String::new(), matched: Vec::new() };
            let facets = q.facets.then(|| self.facets(&[], &SearchQuery::default()));
            return SearchResults { total: 1, hits: vec![hit], concepts: Vec::new(), facets };
        }
        let subject = q.question.then(|| search::subject(&q.q));
        let query = Query::new(kb, subject.as_deref().unwrap_or(&q.q));
        if q.question && query.is_empty() {
            return SearchResults { total: 0, hits: Vec::new(), concepts: Vec::new(), facets: None };
        }
        let mut found: Vec<(usize, f64)> = if query.is_empty() {
            (0..self.papers.len()).map(|i| (i, 0.0)).collect()
        } else {
            // One word out of three does not answer a question.
            self.index.find_from(&query, if q.question { query.most_words() } else { 0 })
        };
        found.retain(|(i, _)| query.quoted_in(&self.papers[*i]));
        let facets = q.facets.then(|| self.facets(&found, q));
        let mut scored = found;
        scored.retain(|(i, _)| self.passes(&self.papers[*i], q, Except::Nothing));
        self.order(&mut scored, if query.is_empty() && q.sort == Sort::Relevance { Sort::Newest } else { q.sort });
        let total = scored.len();
        let offset = q.offset.unwrap_or(0);
        let limit = q.limit.unwrap_or(20).min(500);
        let hits = scored
            .into_iter()
            .skip(offset)
            .take(limit)
            .map(|(i, score)| {
                let p = &self.papers[i];
                Hit {
                    paper: p.clone(),
                    score: (score * 1000.0).round() / 1000.0,
                    snippet: if query.is_empty() { String::new() } else { search::snippet(&p.summary, &query.terms) },
                    matched: self.index.matched(i, &query.terms),
                }
            })
            .collect();
        SearchResults { total, hits, concepts: query.concepts, facets }
    }

    fn order(&self, found: &mut [(usize, f64)], sort: Sort) {
        let p = |i: usize| &self.papers[i];
        // Ties go to the later submission, then to the better match.
        let tie = |a: &(usize, f64), b: &(usize, f64)| {
            p(b.0).snark_express_id.cmp(&p(a.0).snark_express_id).then(b.1.total_cmp(&a.1)).then(a.0.cmp(&b.0))
        };
        match sort {
            Sort::Relevance => {}
            Sort::Newest => found.sort_by(|a, b| p(b.0).date.cmp(&p(a.0).date).then_with(|| tie(a, b))),
            Sort::Oldest => found.sort_by(|a, b| {
                let key = |i: usize| (p(i).date.is_none(), &p(i).date);
                key(a.0).cmp(&key(b.0)).then_with(|| tie(a, b))
            }),
            Sort::Added => found.sort_by(|a, b| p(b.0).added.cmp(&p(a.0).added).then_with(|| tie(a, b))),
            Sort::Active => found.sort_by(|a, b| p(b.0).last_comment.cmp(&p(a.0).last_comment).then_with(|| tie(a, b))),
            Sort::Top => found.sort_by(|a, b| p(b.0).votes.cmp(&p(a.0).votes).then_with(|| tie(a, b))),
            Sort::Hot => {
                let now = Utc::now();
                let heat: HashMap<usize, f64> = found.iter().map(|(i, _)| (*i, hotness(p(*i), now))).collect();
                found.sort_by(|a, b| heat[&b.0].total_cmp(&heat[&a.0]).then_with(|| tie(a, b)));
            }
        }
    }

    fn facets(&self, found: &[(usize, f64)], q: &SearchQuery) -> Facets {
        let under =
            |except: Except| found.iter().map(|(i, _)| &self.papers[*i]).filter(move |p| self.passes(p, q, except));
        // Tags count the papers below them, as choosing them would.
        let mut carried: HashMap<&str, usize> = HashMap::new();
        let mut counts = vec![0usize; self.tags.len()];
        for p in under(Except::Tag) {
            for t in &p.tags {
                *carried.entry(t.as_str()).or_default() += 1;
            }
            for (i, below) in self.taxonomy.below.iter().enumerate() {
                if p.tags.iter().any(|t| below.contains(t)) {
                    counts[i] += 1;
                }
            }
        }
        let mut tags: Vec<TagCount> = self
            .tags
            .iter()
            .zip(counts)
            .filter(|(_, n)| *n > 0)
            .map(|(t, count)| TagCount {
                name: t.name.clone(),
                label: t.label.clone(),
                parents: t.parents.clone(),
                aliases: t.aliases.clone(),
                count,
            })
            .collect();
        // Tags the taxonomy does not know, from other sources.
        tags.extend(carried.into_iter().filter(|(t, _)| self.taxonomy.resolve(t).is_none()).map(|(t, count)| {
            TagCount { name: t.to_string(), label: None, parents: Vec::new(), aliases: Vec::new(), count }
        }));
        tags.sort_by(|a, b| b.count.cmp(&a.count).then(a.name.cmp(&b.name)));

        // A venue goes by the name most of its papers give it.
        let mut spellings: BTreeMap<(String, String), BTreeMap<&str, usize>> = BTreeMap::new();
        for v in under(Except::Venue).filter_map(|p| p.venue.as_deref()) {
            if let Some(key) = venue_key(v) {
                *spellings.entry(key).or_default().entry(v.trim()).or_default() += 1;
            }
        }
        let mut venues: Vec<VenueCount> = spellings
            .into_values()
            .filter_map(|names| {
                let count = names.values().sum();
                let name = names.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(a.0)))?.0;
                let (series, year) = venue_parts(name)?;
                Some(VenueCount { name: name.to_string(), series, year, count })
            })
            .collect();
        venues.sort_by(|a, b| b.year.cmp(&a.year).then(b.count.cmp(&a.count)).then(a.name.cmp(&b.name)));

        let mut years: BTreeMap<u16, usize> = BTreeMap::new();
        for y in under(Except::Years).filter_map(Paper::year) {
            *years.entry(y).or_default() += 1;
        }
        const SHOWS: [(Show, &str, &str); 8] = [
            (Show::Here, "here", "In this folder"),
            (Show::Broken, "broken", "Broken, not repaired"),
            (Show::Questioned, "questioned", "With open questions"),
            (Show::Repaired, "repaired", "Broken, then repaired"),
            (Show::Superseded, "superseded", "Superseded"),
            (Show::Discussed, "discussed", "Discussed"),
            (Show::Undiscussed, "undiscussed", "Not discussed yet"),
            (Show::Bibliography, "bibliography", "In Kurt's knowledge base"),
        ];
        let mut show: Vec<Count> =
            SHOWS.iter().map(|(_, id, name)| Count { id: id.to_string(), name: name.to_string(), count: 0 }).collect();
        for p in under(Except::Show) {
            for (n, (s, _, _)) in show.iter_mut().zip(SHOWS) {
                n.count += usize::from(self.shows(p, s, q));
            }
        }
        show.retain(|c| c.count > 0);
        Facets {
            tags,
            venues,
            years: years
                .into_iter()
                .rev()
                .map(|(y, count)| Count { id: y.to_string(), name: y.to_string(), count })
                .collect(),
            show,
        }
    }

    /// The paper named by an identifier or a link: a corpus id, a page of
    /// SNARK Express, an ePrint number, an arXiv identifier, a DOI, or the
    /// address the paper is known under.
    pub fn resolve(&self, text: &str) -> Option<&Paper> {
        let t = text.trim();
        if t.is_empty() || t.contains(char::is_whitespace) && !t.to_lowercase().starts_with(['e', 'a', 'i']) {
            return None;
        }
        if let Some(p) = self.get(t) {
            return Some(p);
        }
        static PAGE: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?i)^(?:(?:https?://)?[\w.-]*snark\.?express[\w.-]*/paper/|se:|#)(\d+)(?:[/?#].*)?$")
                .expect("valid regex")
        });
        if let Some(n) = PAGE.captures(t).and_then(|c| c[1].parse::<u64>().ok()) {
            return self.papers.iter().find(|p| p.snark_express_id == Some(n));
        }
        // Only an identifier on its own, not a sentence that mentions one.
        let link = t.starts_with("http://") || t.starts_with("https://");
        static NUMBER: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?i)^(?:(?:iacr\s*)?e-?print|iacr|arxiv)?\s*[:#]?\s*([\w.-]*/?\d[\w.]*)$")
                .expect("valid regex")
        });
        if link || NUMBER.is_match(t) {
            if let Some(e) = normalize::parse_eprint(t) {
                return self.papers.iter().find(|p| p.eprint.as_deref() == Some(e.as_str()));
            }
            if let Some(a) = normalize::parse_arxiv(t) {
                return self.papers.iter().find(|p| p.arxiv.as_deref() == Some(a.as_str()));
            }
        }
        if (link || t.starts_with("10.") || t.starts_with("doi:"))
            && let Some(d) = normalize::doi_from_text(t)
        {
            return self.papers.iter().find(|p| p.doi.as_deref().is_some_and(|x| x.eq_ignore_ascii_case(&d)));
        }
        link.then(|| {
            let bare = |u: &str| u.split(['#', '?']).next().unwrap_or(u).trim_end_matches('/').to_lowercase();
            let want = bare(t);
            self.papers.iter().find(|p| p.url.iter().chain(p.pdf_url.iter()).any(|u| bare(u) == want))
        })
        .flatten()
    }

    /// The paper a document is a copy of, by its title.
    pub fn by_title(&self, title: &str) -> Option<&Paper> {
        let key = normalize::title_key(title);
        if key.len() < 12 {
            return None;
        }
        self.papers.iter().find(|p| normalize::title_key(&p.title) == key)
    }

    /// The papers behind the entries of a bibliography, where the corpus has
    /// them: known by the title in an entry, or by its ePrint number.
    pub fn cited(&self, entries: &[&str]) -> Vec<Option<&Paper>> {
        let titles: Vec<(String, &Paper)> = self
            .papers
            .iter()
            .map(|p| (format!(" {} ", normalize::title_key(&p.title)), p))
            .filter(|(t, _)| t.len() >= 18 && t.split_whitespace().count() >= 3)
            .collect();
        entries
            .iter()
            .map(|entry| {
                let text = format!(" {} ", normalize::title_key(entry));
                titles
                    .iter()
                    .filter(|(t, _)| text.contains(t.as_str()))
                    .max_by_key(|(t, _)| t.len())
                    .map(|x| x.1)
                    .or_else(|| {
                        let number = EPRINT_NUMBER.captures(entry)?;
                        self.get(&format!("eprint:{}/{}", &number[1], &number[2]))
                    })
            })
            .collect()
    }

    /// Papers related to `id`: linked to it, on the same subjects, by the
    /// same people, or worded alike.
    pub fn related(&self, id: &str, k: usize) -> Vec<Hit> {
        let Some(&me) = self.by_id.get(id) else { return Vec::new() };
        let p = &self.papers[me];
        let mut terms: Vec<(String, f64)> = search::tokenize(&p.title).into_iter().map(|t| (t, 1.0)).collect();
        terms.extend(p.topics.iter().take(6).map(|c| (format!("concept:{c}"), 2.0)));
        terms.dedup();
        // A tag few papers carry says more than a common one.
        let n = self.papers.len() as f64;
        let mut carried: HashMap<&str, f64> = HashMap::new();
        for q in &self.papers {
            for t in q.tags.iter().filter(|t| p.tags.contains(t)) {
                *carried.entry(t.as_str()).or_default() += 1.0;
            }
        }
        let mut scores: HashMap<usize, f64> = self.index.rank(&terms).into_iter().collect();
        for (i, q) in self.papers.iter().enumerate() {
            let shared = q.topics.iter().filter(|t| p.topics.contains(t)).count() as f64;
            let union = (q.topics.len() + p.topics.len()) as f64 - shared;
            let mut s = if union > 0.0 { 5.0 * shared / union } else { 0.0 };
            for t in q.tags.iter().filter(|t| p.tags.contains(t)) {
                s += 0.8 * (n / carried.get(t.as_str()).copied().unwrap_or(1.0)).ln();
            }
            s += 4.0 * q.authors.iter().filter(|a| p.authors.contains(a)).count().min(3) as f64;
            if s > 0.0 {
                *scores.entry(i).or_default() += s;
            }
        }
        scores.remove(&me);
        // What is recorded as related has its own place.
        let linked: HashSet<&str> = p.relations.iter().filter_map(|r| r.other_id.as_deref()).collect();
        let mut out: Vec<(usize, f64)> =
            scores.into_iter().filter(|(i, _)| !linked.contains(self.papers[*i].id.as_str())).collect();
        out.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        out.into_iter()
            .take(k)
            .map(|(i, score)| Hit {
                paper: self.papers[i].clone(),
                score: (score * 1000.0).round() / 1000.0,
                snippet: String::new(),
                matched: Vec::new(),
            })
            .collect()
    }

    /// Papers broken and not repaired, the latest first, and the questions
    /// nobody has answered.
    pub fn open_problems(&self, tag: Option<&str>) -> OpenProblems {
        let filed = |p: &Paper| tag.is_none_or(|t| self.taxonomy.covers(t, &p.tags));
        let mut broken: Vec<Paper> =
            self.papers.iter().filter(|p| p.standing == Some(Standing::Broken) && filed(p)).cloned().collect();
        let last_break = |p: &Paper| {
            p.relations.iter().filter(|r| r.direction == "in" && r.kind == "breaks").filter_map(|r| r.at.clone()).max()
        };
        broken.sort_by(|a, b| last_break(b).cmp(&last_break(a)).then(b.date.cmp(&a.date)));
        let concerns = self
            .concerns
            .iter()
            .filter_map(|c| {
                let paper = self.papers.iter().find(|p| p.snark_express_id == Some(c.paper))?;
                filed(paper).then(|| OpenConcern { concern: c.clone(), paper: paper.clone() })
            })
            .collect();
        OpenProblems { broken, concerns }
    }

    /// Everything the corpus and the knowledge base say about a concept.
    pub fn topic_report(&self, kb: &KnowledgeBase, concept: &str, limit: usize) -> Option<TopicReport> {
        let c = kb.concept(concept)?;
        let mut papers: Vec<&Paper> = self.papers.iter().filter(|p| p.topics.iter().any(|t| t == concept)).collect();
        papers.sort_by(|a, b| b.date.cmp(&a.date).then(a.title.cmp(&b.title)));
        let mut by_year: BTreeMap<String, usize> = BTreeMap::new();
        let mut co: BTreeMap<String, usize> = BTreeMap::new();
        for p in &papers {
            if let Some(y) = p.year() {
                *by_year.entry(y.to_string()).or_default() += 1;
            }
            for t in &p.topics {
                if t != concept {
                    *co.entry(t.clone()).or_default() += 1;
                }
            }
        }
        let mut cooccurring: Vec<Count> = co
            .into_iter()
            .map(|(id, count)| Count {
                name: kb.concept(&id).map(|x| x.name.clone()).unwrap_or_else(|| id.clone()),
                id,
                count,
            })
            .collect();
        cooccurring.sort_by(|a, b| b.count.cmp(&a.count).then(a.id.cmp(&b.id)));
        cooccurring.truncate(15);
        let mut facts = Vec::new();
        for f in kb.theory().facts() {
            if f.atom.args().iter().any(|a| matches!(a, kurt_kernel::Term::Sym(s) if s.as_ref() == concept)) {
                facts.push(f.atom.pretty());
            }
        }
        facts.truncate(60);
        Some(TopicReport {
            concept: concept.to_string(),
            name: c.name.clone(),
            kind: c.kind.as_str().to_string(),
            summary: c.summary.clone(),
            areas: topics::concept_areas(kb, concept).into_iter().map(String::from).collect(),
            total: papers.len(),
            papers: papers.into_iter().take(limit).cloned().collect(),
            by_year: by_year.into_iter().map(|(id, count)| Count { name: id.clone(), id, count }).collect(),
            cooccurring,
            facts,
        })
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct TopicReport {
    pub concept: String,
    pub name: String,
    pub kind: String,
    pub summary: String,
    pub areas: Vec<String>,
    pub papers: Vec<Paper>,
    pub total: usize,
    pub by_year: Vec<Count>,
    pub cooccurring: Vec<Count>,
    /// Knowledge-base statements about the concept.
    pub facts: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn venues_have_a_series_and_a_year() {
        assert_eq!(venue_parts("CRYPTO 2025"), Some(("CRYPTO".into(), Some(2025))));
        assert_eq!(venue_parts("IEEE S&P 2021"), Some(("IEEE S&P".into(), Some(2021))));
        assert_eq!(venue_parts("TCC 2016-B"), Some(("TCC".into(), Some(2016))));
        assert_eq!(venue_parts("STOC 2005 (journal version JACM 2009)"), Some(("STOC".into(), Some(2005))));
        assert_eq!(venue_parts("Journal of Cryptology"), Some(("Journal of Cryptology".into(), None)));
        assert_eq!(venue_parts("IACR Cryptology ePrint Archive"), None);
        assert_eq!(venue_parts(" "), None);
    }

    #[test]
    fn a_venue_without_what_introduces_it() {
        for (said, venue) in [
            ("Published by the IACR in CRYPTO 2026", Some("CRYPTO 2026")),
            ("Published elsewhere. Minor revision. ACM CCS 2026", Some("ACM CCS 2026")),
            ("A minor revision of an IACR publication in EUROCRYPT 2025", Some("EUROCRYPT 2025")),
            ("TCC 2024", Some("TCC 2024")),
            ("Preprint.", None),
            ("Unknown where it was published", None),
            (" ", None),
        ] {
            assert_eq!(venue_named(said).as_deref(), venue, "{said}");
        }
    }

    #[test]
    fn a_question_finds_papers_on_its_subject() {
        let paper = |title: &str| Paper { id: title.to_lowercase(), title: title.into(), ..Paper::default() };
        let mut c = Corpus::default();
        c.merge(vec![
            paper("Time-Lock Puzzles from Randomized Encodings"),
            paper("Merkle Puzzles Are Optimal"),
            paper("What Is Known about Known Results"),
        ]);
        let ask = |q: &str| {
            let found = c.search(None, &SearchQuery { q: q.into(), question: true, ..SearchQuery::default() });
            found.hits.into_iter().map(|h| h.paper.title).collect::<Vec<_>>()
        };
        assert_eq!(ask("What is known about time-lock puzzles?"), ["Time-Lock Puzzles from Randomized Encodings"]);
        assert_eq!(ask("Are Merkle puzzles any good?"), ["Merkle Puzzles Are Optimal"]);
        // One word of several is no answer, and a question without a
        // subject has none.
        assert!(ask("Is WhatsApp secure against time travel?").is_empty());
        assert!(ask("What is known?").is_empty());
    }

    #[test]
    fn one_venue_by_any_of_its_names() {
        let same = |a: &str, b: &str| venue_key(a).is_some() && venue_key(a) == venue_key(b);
        assert!(same("ACM CCS 2026", "CCS 2026"));
        assert!(same("Usenix Security 2026", "USENIX Security Symposium 2026"));
        assert!(same("IEEE S&P 2021", "S&P, 2021"));
        assert!(same("IEEE Symposium on Security and Privacy 2021", "Oakland 2021"));
        assert!(!same("CCS 2026", "CCS 2025"));
        assert!(!same("TCC 2016-A", "TCC 2016-B"));
        assert!(!same("IEEE Transactions on Computers", "ACM Transactions on Computers"));

        let paper = |id: &str, venue: &str| Paper {
            id: id.into(),
            title: format!("On {id}"),
            venue: Some(venue.into()),
            ..Paper::default()
        };
        let mut c = Corpus::default();
        c.merge(vec![paper("a", "ACM CCS 2026"), paper("b", "CCS 2026"), paper("c", "ACM CCS 2026")]);
        let find = |venue: &str| {
            let q = SearchQuery { venue: Some(venue.into()), facets: true, ..SearchQuery::default() };
            c.search(None, &q)
        };
        let r = find("CCS 2026");
        assert_eq!(r.total, 3);
        let venues = r.facets.unwrap().venues;
        assert_eq!((venues.len(), venues[0].name.as_str(), venues[0].count), (1, "ACM CCS 2026", 3));
        assert_eq!(find("CCS").total, 3);
        assert_eq!(find("CCS 2025").total, 0);
    }

    #[test]
    fn a_tag_covers_what_is_below_it() {
        let tag = |name: &str, label: Option<&str>, parents: &[&str], aliases: &[&str]| Tag {
            name: name.into(),
            label: label.map(String::from),
            parents: parents.iter().map(|s| s.to_string()).collect(),
            aliases: aliases.iter().map(|s| s.to_string()).collect(),
        };
        let t = Taxonomy::new(&[
            tag("signature", None, &[], &[]),
            tag("blind signature", None, &["signature"], &[]),
            tag("falcon", None, &["lattice", "signature"], &["fn-dsa"]),
            tag("lattice", None, &[], &[]),
            tag("pcs", Some("Polynomial commitment scheme"), &[], &[]),
        ]);
        let has = |tags: &[&str]| tags.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(t.covers("signature", &has(&["blind signature"])));
        assert!(t.covers("Lattice", &has(&["falcon"])) && t.covers("signature", &has(&["falcon"])));
        assert!(!t.covers("blind signature", &has(&["signature"])));
        assert!(t.covers("FN-DSA", &has(&["falcon"])));
        assert!(t.covers("polynomial commitment scheme", &has(&["pcs"])));
        // Without a taxonomy, a tag is only itself.
        assert!(Taxonomy::default().covers("zk", &has(&["ZK"])));
        assert!(!Taxonomy::default().covers("zk", &has(&["snark"])));
    }

    #[test]
    fn hot_papers_cool_down() {
        let now = DateTime::parse_from_rfc3339("2026-01-10T00:00:00Z").unwrap().with_timezone(&Utc);
        let p = |added: &str, votes: i64| Paper { added: Some(added.into()), votes: Some(votes), ..Paper::default() };
        let fresh = hotness(&p("2026-01-09T00:00:00Z", 1), now);
        let old = hotness(&p("2025-12-01T00:00:00Z", 9), now);
        assert!(fresh > old, "{fresh} {old}");
        assert!(hotness(&Paper::default(), now) < old);
    }
}
