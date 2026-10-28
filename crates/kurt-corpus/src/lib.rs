//! # kurt-corpus
//!
//! The paper corpus Kurt does research with. Papers come from
//! news.snark.express (or any other paper site: its feeds are discovered
//! automatically), from imported feed files, and from the knowledge base's
//! own bibliography, which seeds the corpus offline. Every paper is
//! classified by the knowledge base (the concepts it is about and their
//! research areas) and indexed for BM25 search with concept-aware query
//! expansion.

pub mod fetch;
pub mod normalize;
pub mod paper;
pub mod parse;
pub mod search;
pub mod seed;
pub mod snarkexpress;
pub mod topics;

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use kurt_kb::KnowledgeBase;
use serde::{Deserialize, Serialize};

#[cfg(feature = "net")]
pub use fetch::HttpFetcher;
pub use fetch::{
    Attempt, EnrichReport, FetchError, Fetched, Fetcher, Offline, SNARK_EXPRESS, SiteSync, SyncOptions,
    default_fetcher, download_pdf, enrich, sync_site,
};
pub use paper::Paper;
pub use parse::{Format, Parsed, parse_document};
pub use search::Index;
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct MergeStats {
    pub added: usize,
    pub updated: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Corpus {
    pub papers: Vec<Paper>,
    #[serde(default)]
    pub syncs: Vec<SyncRecord>,
    #[serde(skip)]
    index: Index,
    #[serde(skip)]
    by_id: HashMap<String, usize>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Sort {
    #[default]
    Relevance,
    Newest,
    Oldest,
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

impl Corpus {
    /// The bibliography of the knowledge base, classified and indexed.
    pub fn seed(kb: &KnowledgeBase) -> Corpus {
        let mut c = Corpus { papers: seed::seed_papers(kb), ..Corpus::default() };
        c.annotate(kb);
        c
    }

    pub fn load(path: &Path) -> Result<Corpus, CorpusError> {
        let text = std::fs::read_to_string(path)?;
        let mut c: Corpus = serde_json::from_str(&text)?;
        c.reindex();
        Ok(c)
    }

    /// Loads `path` when it exists, otherwise seeds from the knowledge base;
    /// either way the seed papers are present and every paper is annotated
    /// with the current knowledge base.
    pub fn open(path: &Path, kb: &KnowledgeBase) -> Result<Corpus, CorpusError> {
        let mut c = if path.exists() { Corpus::load(path)? } else { Corpus::default() };
        c.merge(seed::seed_papers(kb));
        c.annotate(kb);
        Ok(c)
    }

    /// Writes atomically (temporary file, then rename).
    pub fn save(&self, path: &Path) -> Result<(), CorpusError> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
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
    }

    /// Recomputes topics and areas of every paper and the search index.
    pub fn annotate(&mut self, kb: &KnowledgeBase) {
        for p in &mut self.papers {
            topics::annotate(kb, p);
        }
        self.reindex();
    }

    /// Adds papers, merging records of the same paper: same id, same ePrint
    /// or arXiv identifier, or the same title. Call [`Corpus::annotate`]
    /// afterwards.
    pub fn merge(&mut self, papers: Vec<Paper>) -> MergeStats {
        let mut stats = MergeStats::default();
        let mut by_key: HashMap<String, usize> = HashMap::new();
        for (i, p) in self.papers.iter().enumerate() {
            for k in keys(p) {
                by_key.entry(k).or_insert(i);
            }
        }
        for p in papers {
            let found = keys(&p).iter().find_map(|k| by_key.get(k).copied());
            match found {
                Some(i) => {
                    let before = self.papers[i].clone();
                    self.papers[i].absorb(p);
                    if self.papers[i] != before {
                        stats.updated += 1;
                    }
                    for k in keys(&self.papers[i]) {
                        by_key.entry(k).or_insert(i);
                    }
                }
                None => {
                    let i = self.papers.len();
                    for k in keys(&p) {
                        by_key.entry(k).or_insert(i);
                    }
                    self.papers.push(p);
                    stats.added += 1;
                }
            }
        }
        self.reindex();
        stats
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
        let stats = self.merge(s.papers.clone());
        self.annotate(kb);
        let error = (s.papers.is_empty()).then(|| s.summary());
        self.syncs.push(SyncRecord {
            at: chrono::Utc::now().to_rfc3339(),
            source: s.source.clone(),
            base: s.base.clone(),
            endpoint: s.endpoint.clone(),
            received: s.papers.len(),
            added: stats.added,
            updated: stats.updated,
            error,
        });
        if self.syncs.len() > 50 {
            let drop = self.syncs.len() - 50;
            self.syncs.drain(..drop);
        }
        (s, stats)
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

    pub fn get(&self, id: &str) -> Option<&Paper> {
        self.by_id.get(id).map(|&i| &self.papers[i])
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut Paper> {
        self.by_id.get(id).copied().map(move |i| &mut self.papers[i])
    }

    /// Query terms, expanded with the concepts the query names.
    pub fn query_terms(kb: Option<&KnowledgeBase>, q: &str) -> (Vec<(String, f64)>, Vec<String>) {
        let mut terms: Vec<(String, f64)> = search::tokenize(q).into_iter().map(|t| (t, 1.0)).collect();
        let mut concepts = Vec::new();
        if let Some(kb) = kb {
            let (_, mentions) = kb.lexicon().find(q);
            for m in mentions {
                if !concepts.contains(&m.concept) {
                    terms.push((format!("concept:{}", m.concept), 2.0));
                    concepts.push(m.concept);
                }
            }
        }
        terms.dedup();
        (terms, concepts)
    }

    fn passes(&self, p: &Paper, q: &SearchQuery) -> bool {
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
            let a = a.to_lowercase();
            if !p.authors.iter().any(|x| x.to_lowercase().contains(&a)) {
                return false;
            }
        }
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
        true
    }

    pub fn search(&self, kb: Option<&KnowledgeBase>, q: &SearchQuery) -> SearchResults {
        let (terms, concepts) = Corpus::query_terms(kb, &q.q);
        let mut scored: Vec<(usize, f64)> =
            if terms.is_empty() { (0..self.papers.len()).map(|i| (i, 0.0)).collect() } else { self.index.rank(&terms) };
        scored.retain(|(i, _)| self.passes(&self.papers[*i], q));
        let date = |i: usize| self.papers[i].date.clone().unwrap_or_default();
        match (q.sort, terms.is_empty()) {
            (Sort::Newest, _) | (Sort::Relevance, true) => {
                scored.sort_by(|a, b| date(b.0).cmp(&date(a.0)).then(b.1.total_cmp(&a.1)))
            }
            (Sort::Oldest, _) => scored.sort_by(|a, b| date(a.0).cmp(&date(b.0)).then(b.1.total_cmp(&a.1))),
            (Sort::Relevance, false) => {}
        }
        let total = scored.len();
        let offset = q.offset.unwrap_or(0);
        let limit = q.limit.unwrap_or(20).min(200);
        let hits = scored
            .into_iter()
            .skip(offset)
            .take(limit)
            .map(|(i, score)| {
                let p = &self.papers[i];
                Hit {
                    paper: p.clone(),
                    score: (score * 1000.0).round() / 1000.0,
                    snippet: if terms.is_empty() { String::new() } else { search::snippet(&p.summary, &terms) },
                    matched: self.index.matched(i, &terms),
                }
            })
            .collect();
        SearchResults { total, hits, concepts }
    }

    /// Papers related to `id`: shared topics plus textual similarity.
    pub fn related(&self, id: &str, k: usize) -> Vec<Hit> {
        let Some(&me) = self.by_id.get(id) else { return Vec::new() };
        let p = &self.papers[me];
        let mut terms: Vec<(String, f64)> = search::tokenize(&p.title).into_iter().map(|t| (t, 1.0)).collect();
        terms.extend(p.topics.iter().take(6).map(|c| (format!("concept:{c}"), 2.0)));
        terms.dedup();
        let mut out: Vec<(usize, f64)> = self
            .index
            .rank(&terms)
            .into_iter()
            .filter(|(i, _)| *i != me)
            .map(|(i, s)| {
                let q = &self.papers[i];
                let shared = q.topics.iter().filter(|t| p.topics.contains(t)).count() as f64;
                let union = (q.topics.len() + p.topics.len()) as f64 - shared;
                let jaccard = if union > 0.0 { shared / union } else { 0.0 };
                (i, s + 5.0 * jaccard)
            })
            .collect();
        out.sort_by(|a, b| b.1.total_cmp(&a.1));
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
    if t.len() >= 24 && !paper::looks_placeholder(&p.title) {
        k.push(format!("title:{t}"));
    }
    k
}
