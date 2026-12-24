//! # kurt-corpus
//!
//! The paper corpus Kurt does research with. Papers come from the database
//! of news.snark.express, read through its public API (or from any other
//! paper site: its feeds are discovered automatically), from imported feed
//! files, and from the knowledge base's own bibliography, which seeds the
//! corpus offline. Every paper is classified by the knowledge base (the
//! concepts it is about and their research areas) and indexed for BM25
//! search with concept-aware query expansion.

pub mod bibtex;
pub mod browse;
pub mod fetch;
pub mod normalize;
pub mod paper;
pub mod parse;
pub mod search;
pub mod seed;
pub mod snarkexpress;
pub mod topics;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::time::Duration;

use kurt_kb::KnowledgeBase;
use serde::{Deserialize, Serialize};

pub use browse::{
    Facets, Hit, OpenConcern, OpenProblems, SearchQuery, SearchResults, Show, Sort, Taxonomy, TopicReport,
};
#[cfg(feature = "net")]
pub use fetch::HttpFetcher;
pub use fetch::{
    Attempt, EnrichReport, FetchError, Fetched, Fetcher, Offline, SNARK_EXPRESS, SiteSync, SyncOptions,
    default_fetcher, download_pdf, enrich, file_fetcher, sync_site,
};
pub use paper::{Paper, Relation, Standing};
pub use parse::{Format, Parsed, parse_document};
pub use search::Index;
pub use snarkexpress::{Comment, Concern, Tag};
pub use topics::{AREAS, Area, CitingFact};

#[derive(Debug, thiserror::Error)]
pub enum CorpusError {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("corpus file: {0}")]
    Json(#[from] serde_json::Error),
}

/// A record of one sync, kept with the corpus.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SyncRecord {
    pub at: String,
    pub source: String,
    pub base: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
    pub received: usize,
    pub added: usize,
    pub updated: usize,
    /// Papers the site no longer lists.
    #[serde(default)]
    pub removed: usize,
    /// How many papers the site has, when it says so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<usize>,
    /// What could not be received; nothing when all of it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct MergeStats {
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Corpus {
    pub papers: Vec<Paper>,
    #[serde(default)]
    pub syncs: Vec<SyncRecord>,
    /// The tag taxonomy of SNARK Express.
    #[serde(default)]
    pub tags: Vec<Tag>,
    /// Questions and doubts about papers that nobody has answered.
    #[serde(default)]
    pub concerns: Vec<Concern>,
    /// The knowledge base the papers were classified with.
    #[serde(default)]
    classified_by: String,
    #[serde(skip)]
    index: Index,
    #[serde(skip)]
    taxonomy: Taxonomy,
    #[serde(skip)]
    by_id: HashMap<String, usize>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Count {
    pub id: String,
    pub name: String,
    pub count: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct CorpusStats {
    pub papers: usize,
    pub with_abstract: usize,
    pub with_pdf: usize,
    pub sources: Vec<Count>,
    pub areas: Vec<Count>,
    pub topics: Vec<Count>,
    pub years: Vec<Count>,
    pub authors: Vec<Count>,
    /// Topics whose share of papers in the last twelve months grew most.
    pub rising: Vec<Count>,
    pub last_sync: Option<SyncRecord>,
}

impl Corpus {
    /// The bibliography of the knowledge base, classified and indexed.
    pub fn seed(kb: &KnowledgeBase) -> Corpus {
        let mut c = Corpus { papers: seed::seed_papers(kb), ..Corpus::default() };
        c.annotate(kb);
        c
    }

    fn read(path: &Path) -> Result<Corpus, CorpusError> {
        Ok(serde_json::from_slice(&std::fs::read(path)?)?)
    }

    pub fn load(path: &Path) -> Result<Corpus, CorpusError> {
        let mut c = Corpus::read(path)?;
        c.reindex();
        Ok(c)
    }

    /// Loads `path` when it exists, otherwise seeds from the knowledge base;
    /// either way the seed papers are present and every paper is annotated
    /// with the current knowledge base.
    pub fn open(path: &Path, kb: &KnowledgeBase) -> Result<Corpus, CorpusError> {
        let mut c = if path.exists() { Corpus::read(path)? } else { Corpus::default() };
        c.take_in(seed::seed_papers(kb), false);
        c.annotate(kb);
        Ok(c)
    }

    /// Like [`Corpus::open`], but always gives a corpus. A file that makes no
    /// sense is put aside, not deleted: the papers come back with the next
    /// sync. Also says what went wrong.
    pub fn recover(path: &Path, kb: &KnowledgeBase) -> (Corpus, Option<String>) {
        let e = match Corpus::open(path, kb) {
            Ok(c) => return (c, None),
            Err(e) => e,
        };
        let mut trouble = format!("{} could not be read: {e}", path.display());
        if matches!(e, CorpusError::Json(_)) {
            let aside = path.with_file_name("corpus-unreadable.json");
            if std::fs::rename(path, &aside).is_ok() {
                trouble.push_str(&format!("; it is kept as {}", aside.display()));
            }
        }
        (Corpus::seed(kb), Some(trouble))
    }

    /// Writes atomically (temporary file, then rename).
    pub fn save(&self, path: &Path) -> Result<(), CorpusError> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        // Another process may be saving at the same time.
        let tmp = path.with_extension(format!("json.{}.tmp", std::process::id()));
        std::fs::write(&tmp, serde_json::to_vec(self)?)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.papers.len()
    }

    pub fn is_empty(&self) -> bool {
        self.papers.is_empty()
    }

    fn reindex(&mut self) {
        self.by_id = self.papers.iter().enumerate().map(|(i, p)| (p.id.clone(), i)).collect();
        self.index = Index::build(&self.papers);
        self.taxonomy = Taxonomy::new(&self.tags);
    }

    /// Recomputes what depends on the knowledge base and on other papers:
    /// topics and areas, where each relation leads, and the search index.
    pub fn annotate(&mut self, kb: &KnowledgeBase) {
        let digest = kb.theory().digest();
        let all = self.classified_by != digest;
        self.classified_by = digest.to_string();
        // A paper that is new or has changed has no areas yet; so have the
        // few that nothing is known about, which costs little to try again.
        for p in self.papers.iter_mut().filter(|p| all || p.areas.is_empty()) {
            topics::annotate(kb, p);
        }
        self.link();
        self.reindex();
    }

    /// Points relations at the papers of this corpus, and works out what
    /// they mean for the papers they are about.
    fn link(&mut self) {
        let known: HashMap<u64, (String, String, Option<String>)> = self
            .papers
            .iter()
            .filter_map(|p| Some((p.snark_express_id?, (p.id.clone(), p.title.clone(), p.url.clone()))))
            .collect();
        for p in &mut self.papers {
            for r in &mut p.relations {
                match r.other_snark_express_id.and_then(|n| known.get(&n)) {
                    Some((id, title, url)) => {
                        r.other_id = Some(id.clone());
                        r.other_title = title.clone();
                        r.other_url = url.clone();
                    }
                    None => r.other_id = None,
                }
            }
            p.standing = p.standing();
        }
    }

    /// Adds papers, merging records of the same paper: same id, same ePrint
    /// or arXiv identifier, or the same title. Call [`Corpus::annotate`]
    /// afterwards.
    pub fn merge(&mut self, papers: Vec<Paper>) -> MergeStats {
        let stats = self.take_in(papers, false);
        self.reindex();
        stats
    }

    /// The paper a new record belongs to.
    fn matching(&self, by_key: &HashMap<String, usize>, p: &Paper) -> Option<usize> {
        keys(p).iter().find_map(|k| {
            let i = by_key.get(k).copied()?;
            let q = &self.papers[i];
            // The site's number or the paper's own identifier settle it;
            // looks (a title, a DOI) may deceive.
            let certain = k.starts_with("id:") || (k.starts_with("se:") && q.kb_ref.is_none());
            (certain || !q.conflicts_with(p)).then_some(i)
        })
    }

    /// Merges records; `site` marks them as the records of SNARK Express
    /// itself, which replace what it said before.
    fn take_in(&mut self, papers: Vec<Paper>, site: bool) -> MergeStats {
        let mut stats = MergeStats::default();
        let mut by_key: HashMap<String, usize> = HashMap::new();
        for (i, p) in self.papers.iter().enumerate() {
            for k in keys(p) {
                by_key.entry(k).or_insert(i);
            }
        }
        for p in papers {
            let i = match self.matching(&by_key, &p) {
                Some(i) => {
                    let q = &mut self.papers[i];
                    let mut now = q.clone();
                    if site {
                        now.follow(p)
                    } else {
                        now.absorb(p)
                    }
                    if now != *q {
                        stats.updated += 1;
                        // Its words may have changed: classify it again.
                        now.areas.clear();
                        *q = now;
                    }
                    i
                }
                None => {
                    self.papers.push(p);
                    stats.added += 1;
                    self.papers.len() - 1
                }
            };
            for k in keys(&self.papers[i]) {
                by_key.entry(k).or_insert(i);
            }
        }
        stats
    }

    /// Takes in what a sync received, and records it. When the site gave
    /// its complete list, papers it no longer has leave the corpus, unless
    /// they are also known from elsewhere.
    pub fn apply(&mut self, kb: &KnowledgeBase, s: &SiteSync) -> MergeStats {
        let mut papers = s.papers.clone();
        if s.curated && !s.relations_complete {
            // Relations that were not received again are kept.
            let known: HashMap<u64, &Paper> =
                self.papers.iter().filter_map(|p| p.snark_express_id.map(|n| (n, p))).collect();
            for p in &mut papers {
                let Some(q) = p.snark_express_id.and_then(|n| known.get(&n)) else { continue };
                for r in &q.relations {
                    let same = |x: &Relation| {
                        (&x.kind, &x.direction, x.other_snark_express_id)
                            == (&r.kind, &r.direction, r.other_snark_express_id)
                    };
                    let withdrawn = r.direction == "in" && !p.incoming.contains(&r.kind);
                    if !withdrawn && !p.relations.iter().any(same) {
                        p.relations.push(r.clone());
                    }
                }
            }
        }
        let received = papers.len();
        // Received relations do not carry ids of this corpus yet: without
        // them, unchanged papers compare equal.
        for r in self.papers.iter_mut().flat_map(|p| &mut p.relations) {
            r.other_id = None;
        }
        let mut stats = self.take_in(papers, s.curated);
        if s.complete {
            let listed: HashSet<u64> = s.papers.iter().filter_map(|p| p.snark_express_id).collect();
            let before = self.papers.len();
            for p in &mut self.papers {
                if p.snark_express_id.is_some_and(|n| !listed.contains(&n)) {
                    p.delisted(&s.source);
                }
            }
            self.papers.retain(|p| !p.sources.is_empty());
            stats.removed = before - self.papers.len();
        }
        self.unite();
        if let Some(tags) = &s.tags {
            self.tags = tags.clone();
        }
        if let Some(concerns) = &s.concerns {
            self.concerns = concerns.clone();
        }
        self.annotate(kb);
        self.syncs.push(SyncRecord {
            at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            source: s.source.clone(),
            base: s.base.clone(),
            endpoint: s.endpoint.clone(),
            received,
            added: stats.added,
            updated: stats.updated,
            removed: stats.removed,
            total: s.total,
            error: s.problem(),
        });
        if self.syncs.len() > 50 {
            let drop = self.syncs.len() - 50;
            self.syncs.drain(..drop);
        }
        stats
    }

    /// Joins records that turned out to be the same paper, when a link was
    /// added to one of them.
    fn unite(&mut self) {
        let mut at: HashMap<String, usize> = HashMap::new();
        let mut out: Vec<Paper> = Vec::with_capacity(self.papers.len());
        for p in std::mem::take(&mut self.papers) {
            match at.get(&p.id) {
                Some(&i) => {
                    // The record the site edits is the one to keep.
                    let q: &mut Paper = &mut out[i];
                    let (mut keep, other) =
                        if q.added.is_none() && p.added.is_some() { (p, q.clone()) } else { (q.clone(), p) };
                    keep.absorb(other);
                    *q = keep;
                }
                None => {
                    at.insert(p.id.clone(), out.len());
                    out.push(p);
                }
            }
        }
        self.papers = out;
    }

    /// Syncs a site into the corpus and records the outcome.
    pub fn sync(
        &mut self,
        kb: &KnowledgeBase,
        f: &dyn Fetcher,
        base: &str,
        opts: &SyncOptions,
    ) -> (SiteSync, MergeStats) {
        let s = snarkexpress::sync_any(f, base, snarkexpress::api_from_env().as_deref(), opts);
        let stats = self.apply(kb, &s);
        (s, stats)
    }

    /// Whether it is time to sync `base` again: `every` has passed since a
    /// sync that received everything, and the last attempt was not just now.
    pub fn due(&self, base: &str, every: Duration) -> bool {
        const PAUSE: Duration = Duration::from_secs(10 * 60);
        let host = normalize::host_of(base);
        let age = |r: &SyncRecord| {
            let at = chrono::DateTime::parse_from_rfc3339(&r.at).ok()?;
            // A clock that went back does not stop syncing for good.
            (chrono::Utc::now() - at.with_timezone(&chrono::Utc)).to_std().ok()
        };
        let of_base = || self.syncs.iter().rev().filter(|r| normalize::host_of(&r.base) == host);
        let recent = |r: Option<&SyncRecord>, limit: Duration| r.and_then(age).is_some_and(|a| a < limit);
        !recent(of_base().next(), PAUSE.min(every)) && !recent(of_base().find(|r| r.error.is_none()), every)
    }

    /// Imports a feed, API response or page saved to a file.
    pub fn import(
        &mut self,
        kb: &KnowledgeBase,
        body: &str,
        content_type: Option<&str>,
        name: &str,
    ) -> (Parsed, MergeStats) {
        let parsed = parse_document(body, content_type, "file:///", &format!("import:{name}"));
        let stats = self.merge(parsed.papers.clone());
        self.annotate(kb);
        (parsed, stats)
    }

    /// The paper with an id. A paper whose id changed, because it got an
    /// ePrint number, is still found under its former identifier.
    pub fn get(&self, id: &str) -> Option<&Paper> {
        self.position(id).map(|i| &self.papers[i])
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut Paper> {
        self.position(id).map(|i| &mut self.papers[i])
    }

    fn position(&self, id: &str) -> Option<usize> {
        if let Some(&i) = self.by_id.get(id) {
            return Some(i);
        }
        let (kind, rest) = id.split_once(':')?;
        let is = |slot: &Option<String>| slot.as_deref().is_some_and(|x| x.eq_ignore_ascii_case(rest));
        self.papers.iter().position(|p| match kind {
            "eprint" => is(&p.eprint),
            "arxiv" => is(&p.arxiv),
            "doi" => is(&p.doi),
            "kb" => is(&p.kb_ref),
            "se" => p.snark_express_id.is_some_and(|n| n.to_string() == rest),
            _ => false,
        })
    }

    pub fn stats(&self, kb: &KnowledgeBase) -> CorpusStats {
        let name_of = |c: &str| kb.concept(c).map(|x| x.name.clone()).unwrap_or_else(|| c.to_string());
        let mut sources: BTreeMap<String, usize> = BTreeMap::new();
        let mut areas: BTreeMap<String, usize> = BTreeMap::new();
        let mut topic_counts: BTreeMap<String, usize> = BTreeMap::new();
        let mut years: BTreeMap<String, usize> = BTreeMap::new();
        let mut authors: BTreeMap<String, usize> = BTreeMap::new();
        for p in &self.papers {
            for s in &p.sources {
                *sources.entry(s.split(':').next().unwrap_or(s).to_string()).or_default() += 1;
            }
            for a in &p.areas {
                *areas.entry(a.clone()).or_default() += 1;
            }
            for t in &p.topics {
                *topic_counts.entry(t.clone()).or_default() += 1;
            }
            if let Some(y) = p.year() {
                *years.entry(y.to_string()).or_default() += 1;
            }
            for a in &p.authors {
                *authors.entry(a.clone()).or_default() += 1;
            }
        }
        let top = |m: BTreeMap<String, usize>, n: usize, name: &dyn Fn(&str) -> String| -> Vec<Count> {
            let mut v: Vec<Count> = m.into_iter().map(|(id, count)| Count { name: name(&id), id, count }).collect();
            v.sort_by(|a, b| b.count.cmp(&a.count).then(a.id.cmp(&b.id)));
            v.truncate(n);
            v
        };
        let area_name = |a: &str| topics::area(a).map(|x| x.name.to_string()).unwrap_or_else(|| a.to_string());
        let mut year_list: Vec<Count> =
            years.into_iter().map(|(id, count)| Count { name: id.clone(), id, count }).collect();
        year_list.sort_by(|a, b| a.id.cmp(&b.id));
        CorpusStats {
            papers: self.papers.len(),
            with_abstract: self.papers.iter().filter(|p| !p.summary.is_empty()).count(),
            with_pdf: self.papers.iter().filter(|p| p.pdf_url.is_some()).count(),
            sources: top(sources, 20, &|s| s.to_string()),
            areas: top(areas, 20, &area_name),
            topics: top(topic_counts, 40, &name_of),
            years: year_list,
            authors: top(authors, 30, &|s| s.to_string()),
            rising: self.rising(&name_of),
            last_sync: self.syncs.last().cloned(),
        }
    }

    /// Topics over-represented among dated papers of the last twelve months
    /// relative to older ones.
    fn rising(&self, name_of: &dyn Fn(&str) -> String) -> Vec<Count> {
        let cutoff = (chrono::Utc::now() - chrono::Duration::days(365)).format("%Y-%m-%d").to_string();
        let recent: Vec<&Paper> = self
            .papers
            .iter()
            .filter(|p| p.date.as_deref().is_some_and(|d| d.len() == 10 && d >= cutoff.as_str()))
            .collect();
        let older: Vec<&Paper> =
            self.papers.iter().filter(|p| p.date.as_deref().is_some_and(|d| d < cutoff.as_str())).collect();
        if recent.len() < 5 {
            return Vec::new();
        }
        let share = |set: &[&Paper], t: &str| set.iter().filter(|p| p.topics.iter().any(|x| x == t)).count();
        let mut seen: BTreeMap<String, ()> = BTreeMap::new();
        for p in &recent {
            for t in &p.topics {
                seen.insert(t.clone(), ());
            }
        }
        let mut out: Vec<(String, usize, f64)> = seen
            .into_keys()
            .map(|t| {
                let r = share(&recent, &t);
                let o = share(&older, &t);
                let lift = (r as f64 / recent.len() as f64) / ((o as f64 + 1.0) / (older.len() as f64 + 1.0));
                (t, r, lift)
            })
            .filter(|(_, r, _)| *r >= 2)
            .collect();
        out.sort_by(|a, b| b.2.total_cmp(&a.2));
        out.into_iter().take(15).map(|(id, count, _)| Count { name: name_of(&id), id, count }).collect()
    }
}

/// Keys under which a record can be matched to another record of the same
/// paper.
fn keys(p: &Paper) -> Vec<String> {
    let mut k = vec![format!("id:{}", p.id)];
    if let Some(n) = p.snark_express_id {
        k.push(format!("se:{n}"));
    }
    if let Some(e) = &p.eprint {
        k.push(format!("eprint:{e}"));
    }
    if let Some(a) = &p.arxiv {
        k.push(format!("arxiv:{a}"));
    }
    if let Some(d) = &p.doi {
        k.push(format!("doi:{}", d.to_ascii_lowercase()));
    }
    let t = normalize::title_key(&p.title);
    if !paper::looks_placeholder(&p.title) {
        // A short title needs an author to go with it.
        if t.len() >= 24 {
            k.push(format!("title:{t}"));
        }
        if let Some(by) = p.surname() {
            k.push(format!("title:{t}|{by}"));
        }
    }
    k
}
