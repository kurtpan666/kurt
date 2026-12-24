//! The SNARK Express connector.
//!
//! SNARK Express (news.snark.express) is a community database of
//! cryptography papers, and Kurt's source of papers. Everything it knows is
//! read through its public, read-only JSON API:
//!
//! - `GET /api/papers?sort=new&limit=1000&offset=…`, the whole database, with
//!   abstracts, BibTeX, tags, venues, votes and comment counts;
//! - `GET /api/papers/tags`, the tag taxonomy (full names, broader tags,
//!   aliases);
//! - `GET /api/relations/history`, every edit of the typed relations between
//!   papers (`breaks`, `fixes`, `improves`, `implements`, `supersedes`),
//!   replayed here into the ones that stand;
//! - `GET /api/open-problems`, the questions and correctness concerns nobody
//!   has answered;
//! - `GET /api/papers/:id/comments`, the discussion of one paper, on demand.
//!
//! The API is served from its own origin ([`API`]). Should it move, the
//! site's page names the new one in the `connect-src` directive of its
//! Content-Security-Policy, and Kurt finds it there. A sync takes a handful
//! of requests; the API allows a hundred a minute, and Kurt waits when it is
//! told to. What could not be received is reported, never passed off as a
//! complete copy.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;
use std::time::Duration;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::bibtex;
use crate::fetch::{Attempt, FetchError, Fetcher, SNARK_EXPRESS, SiteSync, SyncOptions, sync_site};
use crate::normalize::{self, host_of};
use crate::paper::{Paper, Relation};
use crate::parse::Format;

/// Where the API lives.
pub const API: &str = "https://snarkexpress.up.railway.app";
/// The name of the source in paper records.
pub const SOURCE: &str = "news.snark.express";

/// Papers per list request, the most the API serves.
const PAGE: usize = 1000;
/// Relation edits per request, the most the API serves.
const EDITS: usize = 200;
/// Relation edits read at most; past this the per-paper lists are used.
const MAX_EDITS: usize = 20_000;
/// Papers whose relations are asked for one by one, when the history does
/// not account for them.
const MAX_SINGLE: usize = 60;
/// Times a request is repeated after the server asked to wait or was busy.
const RETRIES: usize = 2;

/// Whether a URL belongs to SNARK Express: the site, its previews, its API.
pub fn is_snark_express(url: &str) -> bool {
    let h = host_of(&with_scheme(url));
    h == "snark.express"
        || h.ends_with(".snark.express")
        || h == "snarkexpress.pages.dev"
        || h.ends_with(".snarkexpress.pages.dev")
        || is_api_host(&h)
}

fn is_api_host(host: &str) -> bool {
    host == host_of(API)
}

fn with_scheme(url: &str) -> String {
    let url = url.trim().trim_end_matches('/');
    if url.contains("://") { url.to_string() } else { format!("https://{url}") }
}

/// The origin of an API address: `https://host/api/` → `https://host`.
fn origin_of(url: &str) -> String {
    let url = with_scheme(url);
    let end = url.find("://").and_then(|i| url[i + 3..].find('/').map(|j| i + 3 + j)).unwrap_or(url.len());
    url[..end].to_string()
}

/// The page of a paper on the site.
pub fn paper_page(id: u64) -> String {
    format!("{SNARK_EXPRESS}/paper/{id}")
}

/// The API origin to use instead of the known one: `KURT_SNARK_EXPRESS_API`.
pub fn api_from_env() -> Option<String> {
    std::env::var("KURT_SNARK_EXPRESS_API").ok().filter(|s| !s.trim().is_empty())
}

/// A tag of the site's taxonomy.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tag {
    pub name: String,
    /// The full name behind an abbreviation (`pcs`: "Polynomial commitment
    /// scheme").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Broader tags this one sits under; there may be several.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parents: Vec<String>,
    /// Other names for it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
}

/// A question or a doubt about a paper that nobody has answered.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Concern {
    /// The paper's id on SNARK Express.
    pub paper: u64,
    pub comment: u64,
    /// `question` or `correctness`.
    pub kind: String,
    /// Where in the paper, e.g. "Lemma 4.2".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<String>,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    #[serde(default)]
    pub at: String,
}

/// A comment on a paper, with the replies to it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comment {
    pub id: u64,
    pub by: String,
    pub at: String,
    pub text: String,
    /// What it is about: `correctness`, `readability`, `originality`,
    /// `results`, `ideas`, `question` or `reference`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deleted: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub replies: Vec<Comment>,
}

// ------------------------------------------------------------------ requests

/// A client of one API origin that keeps an account of its requests.
struct Client<'a> {
    f: &'a dyn Fetcher,
    pace: Duration,
    attempts: Vec<Attempt>,
}

impl Client<'_> {
    /// Gets a JSON document. When the server asks to slow down, or is
    /// restarting, waits and asks again.
    fn json(&mut self, url: &str) -> Result<Value, FetchError> {
        let mut tries = 0;
        let r = loop {
            match self.f.get(url) {
                Err(e) if tries < RETRIES && e.retry_after().is_some() => {
                    tries += 1;
                    let wait = e.retry_after().unwrap_or_default().min(Duration::from_secs(65));
                    std::thread::sleep(if self.pace.is_zero() { Duration::ZERO } else { wait });
                }
                other => break other,
            }
        };
        let r = r.and_then(|r| {
            serde_json::from_slice::<Value>(&r.body).map_err(|e| FetchError::Other { detail: format!("not JSON: {e}") })
        });
        self.attempts.push(Attempt {
            url: url.to_string(),
            format: r.is_ok().then_some(Format::Json),
            papers: r.as_ref().ok().and_then(|v| v["papers"].as_array()).map_or(0, Vec::len),
            error: r.as_ref().err().cloned(),
        });
        r
    }
}

/// Origins named in a page's CSP `connect-src` (other than `'self'`).
pub fn csp_connect_origins(html: &str) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    let Some(i) = lower.find("connect-src") else { return Vec::new() };
    let rest = &html[i + "connect-src".len()..];
    // The directive ends at `;`, or at the end of the attribute.
    let end = rest.find([';', '"']).unwrap_or(rest.len());
    let directive = &rest[..end];
    directive
        .split_whitespace()
        .filter(|t| t.starts_with("https://") || t.starts_with("http://"))
        .map(|t| normalize::decode_entities(t).trim_end_matches('/').to_string())
        .collect()
}

fn list_url(origin: &str, offset: usize) -> String {
    format!("{origin}/api/papers?sort=new&limit={PAGE}&offset={offset}")
}

fn is_list(v: &Value) -> bool {
    v["papers"].is_array() && v["pagination"].is_object()
}

/// Finds the API and reads the first page of the list from it: the address
/// given, else the known one, else those the site's page names, else the
/// site itself.
fn first_page(c: &mut Client, site: &str, explicit: Option<&str>) -> Result<(String, Value), FetchError> {
    let mut tried: HashSet<String> = HashSet::new();
    let mut last: Option<FetchError> = None;
    let mut ask = |c: &mut Client, origin: String| -> Option<(String, Value)> {
        if !tried.insert(origin.clone()) {
            return None;
        }
        match c.json(&list_url(&origin, 0)) {
            Ok(v) if is_list(&v) => Some((origin, v)),
            Ok(_) => None,
            Err(e) => {
                last.get_or_insert(e);
                None
            }
        }
    };
    if let Some(e) = explicit {
        if let Some(found) = ask(c, origin_of(e)) {
            return Ok(found);
        }
    } else {
        if let Some(found) = ask(c, API.to_string()) {
            return Ok(found);
        }
        let page = c.f.get(site);
        c.attempts.push(Attempt {
            url: site.to_string(),
            format: page.is_ok().then_some(Format::Html),
            papers: 0,
            error: page.as_ref().err().cloned(),
        });
        if let Ok(p) = page {
            for origin in csp_connect_origins(&String::from_utf8_lossy(&p.body)) {
                if let Some(found) = ask(c, origin) {
                    return Ok(found);
                }
            }
            if let Some(found) = ask(c, origin_of(site)) {
                return Ok(found);
            }
        }
    }
    Err(last.unwrap_or(FetchError::Other { detail: "no SNARK Express API found".into() }))
}

// -------------------------------------------------------------------- papers

fn text(v: &Value) -> Option<String> {
    v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(String::from)
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().map(|a| a.iter().filter_map(text).collect()).unwrap_or_default()
}

/// The date a paper came out, as well as it is known: the date on record,
/// else the year of its BibTeX entry, ePrint number or arXiv identifier. The
/// day it was submitted to the site is not its date.
fn date_of(row: &Value, p: &Paper) -> Option<String> {
    row["published_date"]
        .as_str()
        .and_then(normalize::parse_date)
        .or_else(|| p.bibtex.as_deref().and_then(|b| bibtex::field(b, "year")).and_then(|y| normalize::parse_date(&y)))
        .or_else(|| p.eprint.as_deref().map(|e| e[..4].to_string()))
        .or_else(|| {
            let a = p.arxiv.as_deref()?;
            let yy: u32 = a.get(..2)?.parse().ok()?;
            Some(format!("20{yy:02}"))
        })
}

/// One row of `GET /api/papers` as a paper record.
pub fn paper_from_row(row: &Value) -> Option<Paper> {
    let id = row["id"].as_u64()?;
    let bib = text(&row["bib_entry"]).filter(|b| bibtex::key_of(b).is_some());
    let mut p = Paper {
        title: text(&row["title"])?,
        authors: row["authors"].as_str().map(normalize::split_authors).unwrap_or_default(),
        summary: text(&row["abstract"]).unwrap_or_default(),
        url: text(&row["url"]),
        venue: text(&row["conference"]).as_deref().and_then(crate::browse::venue_named),
        tags: strings(&row["tags"]),
        sources: vec![SOURCE.to_string()],
        snark_express_id: Some(id),
        added: text(&row["created_at"]),
        votes: row["vote_count"].as_i64(),
        comments: row["comment_count"].as_u64(),
        last_comment: text(&row["last_comment_at"]),
        incoming: strings(&row["incoming_relations"]),
        ..Paper::default()
    };
    if let Some(b) = &bib {
        p.eprint = normalize::eprint_from_text(b);
        p.arxiv = normalize::arxiv_from_text(b);
        p.doi = normalize::doi_from_text(b);
    }
    // Without an address of its own, the paper is where it is discussed.
    if p.url.is_none() {
        p.url = Some(paper_page(id));
    }
    // The link says more about which paper this is than the entry does.
    let from_link = p.url.as_deref().and_then(normalize::eprint_from_url);
    p.eprint = from_link.or(p.eprint.take());
    p.bibtex = bib;
    p.date = date_of(row, &p);
    Some(p.finish())
}

static FEED_ITEM: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?s)^\s*(?:Authors:\s*(?P<authors>.*?)\s*)?(?:Abstract:\s*(?P<abstract>.*?)\s*)?(?:Published:\s*(?P<date>[\d-]+)\s*)?(?:Original:\s*(?P<url>https?://\S+)\s*)?Submitted by:.*$",
    )
    .expect("valid regex")
});

/// A paper from the site's RSS feed. Its items link to the site's own page
/// and list everything else in the description: "Authors: … Abstract: …
/// Published: … Original: … Submitted by: … Votes: …".
fn paper_from_feed(mut p: Paper) -> Paper {
    p.sources = vec![SOURCE.to_string()];
    let own = p.url.as_deref().and_then(|u| u.split("/paper/").nth(1)).and_then(|t| t.parse::<u64>().ok());
    let Some(id) = own else { return p };
    p.snark_express_id = Some(id);
    let text = p.summary.clone();
    if let Some(c) = FEED_ITEM.captures(&text) {
        let get = |name: &str| c.name(name).map(|m| m.as_str().trim().to_string()).filter(|s| !s.is_empty());
        p.authors = get("authors").map(|a| normalize::split_authors(&a)).unwrap_or_default();
        p.summary = get("abstract").unwrap_or_default();
        // The date of the item is that of the submission.
        p.date = get("date").and_then(|d| normalize::parse_date(&d));
        p.url = get("url").or_else(|| Some(paper_page(id)));
        p.pdf_url = None;
        p.eprint = None;
        p.arxiv = None;
        p.id = String::new();
    }
    p.finish()
}

/// Papers submitted twice have one record: the older one, with what is known
/// about either. Returns the records, and for every id the id it went by.
fn fold(papers: Vec<Paper>) -> (Vec<Paper>, HashMap<u64, u64>) {
    let mut by_id: BTreeMap<String, usize> = BTreeMap::new();
    let mut out: Vec<Paper> = Vec::with_capacity(papers.len());
    let mut goes_by = HashMap::new();
    for p in papers {
        let Some(n) = p.snark_express_id else { continue };
        match by_id.get(&p.id) {
            Some(&i) => {
                let q = &mut out[i];
                let (mut keep, other) =
                    if q.snark_express_id.unwrap_or(n) <= n { (q.clone(), p) } else { (p, q.clone()) };
                let main = keep.snark_express_id.unwrap_or(n);
                keep.comments = Some(keep.comments.unwrap_or(0) + other.comments.unwrap_or(0));
                keep.last_comment = keep.last_comment.max(other.last_comment);
                keep.votes = keep.votes.max(other.votes);
                for t in other.tags {
                    if !keep.tags.contains(&t) {
                        keep.tags.push(t);
                    }
                }
                for k in other.incoming {
                    if !keep.incoming.contains(&k) {
                        keep.incoming.push(k);
                    }
                }
                for id in goes_by.values_mut().filter(|v| Some(**v) == other.snark_express_id) {
                    *id = main;
                }
                goes_by.insert(n, main);
                goes_by.insert(main, main);
                *q = keep;
            }
            None => {
                by_id.insert(p.id.clone(), out.len());
                goes_by.insert(n, n);
                out.push(p);
            }
        }
    }
    (out, goes_by)
}

// ----------------------------------------------------------------- relations

/// "source kind target", as the site records it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Edge {
    source: u64,
    kind: String,
    target: u64,
    evidence: Option<String>,
    note: Option<String>,
    by: Option<String>,
    at: Option<String>,
}

fn edge(source: &Value, target: &Value, v: &Value) -> Option<Edge> {
    Some(Edge {
        source: source.as_u64()?,
        kind: text(&v["kind"])?,
        target: target.as_u64()?,
        evidence: text(&v["evidence"]),
        note: text(&v["note"]),
        by: text(&v["username"]),
        at: text(&v["created_at"]),
    })
}

/// Replays the edit log (newest first, as served) into the relations that
/// stand.
fn replay(edits: &[Value]) -> Vec<Edge> {
    let mut standing: BTreeMap<u64, Edge> = BTreeMap::new();
    let mut hidden: BTreeMap<u64, Edge> = BTreeMap::new();
    for e in edits.iter().rev() {
        let Some(id) = e["relation"].as_u64() else { continue };
        let as_logged = edge(&e["source"], &e["target"], e);
        match e["action"].as_str().unwrap_or("") {
            "add" => {
                hidden.remove(&id);
                if let Some(x) = as_logged {
                    standing.insert(id, x);
                }
            }
            "withdraw" => {
                standing.remove(&id);
                hidden.remove(&id);
            }
            "revoke" => {
                if let Some(x) = standing.remove(&id).or(as_logged) {
                    hidden.insert(id, x);
                }
            }
            "restore" => {
                // Who recorded it is in the original entry, not this one.
                if let Some(x) = hidden.remove(&id).or(as_logged) {
                    standing.insert(id, x);
                }
            }
            _ => {}
        }
    }
    standing.into_values().collect()
}

/// The standing relations of one paper (`GET /api/relations?paper=ID`).
fn relations_of(v: &Value) -> Vec<Edge> {
    v["relations"]
        .as_array()
        .map(|a| a.iter().filter_map(|r| edge(&r["source_id"], &r["target_id"], r)).collect())
        .unwrap_or_default()
}

/// Reads every standing relation. The history gives them all in a request or
/// two; papers whose marks it does not explain are asked about one by one.
/// Returns what was read, and whether that is all of it.
fn relations(c: &mut Client, origin: &str, papers: &[Paper]) -> (Vec<Edge>, bool) {
    let mut edits: Vec<Value> = Vec::new();
    let mut whole = false;
    while !whole && edits.len() < MAX_EDITS {
        match c.json(&format!("{origin}/api/relations/history?limit={EDITS}&offset={}", edits.len())) {
            Ok(Value::Array(a)) => {
                whole = a.len() < EDITS;
                edits.extend(a);
            }
            _ => break,
        }
    }
    // Part of the log says nothing certain: a later edit may undo an earlier.
    let mut edges = if whole { replay(&edits) } else { Vec::new() };
    let missing: Vec<u64> = papers
        .iter()
        .filter(|p| {
            !p.incoming.iter().all(|k| edges.iter().any(|e| Some(e.target) == p.snark_express_id && &e.kind == k))
        })
        .filter_map(|p| p.snark_express_id)
        .collect();
    let mut complete = missing.len() <= MAX_SINGLE;
    for id in missing.into_iter().take(MAX_SINGLE) {
        std::thread::sleep(c.pace);
        match c.json(&format!("{origin}/api/relations?paper={id}")) {
            Ok(v) => {
                for e in relations_of(&v) {
                    if !edges.iter().any(|x| (x.source, &x.kind, x.target) == (e.source, &e.kind, e.target)) {
                        edges.push(e);
                    }
                }
            }
            Err(e) => {
                complete = false;
                if e.host_unreachable() {
                    break;
                }
            }
        }
    }
    (edges, complete)
}

/// Writes the relations into both papers.
fn attach(papers: &mut [Paper], edges: Vec<Edge>, goes_by: &HashMap<u64, u64>) {
    let at: HashMap<u64, usize> =
        papers.iter().enumerate().filter_map(|(i, p)| p.snark_express_id.map(|n| (n, i))).collect();
    let find = |n: u64| goes_by.get(&n).and_then(|m| at.get(m)).copied();
    for e in edges {
        // A relation to a paper that is gone says nothing any more.
        let (Some(s), Some(t)) = (find(e.source), find(e.target)) else { continue };
        if s == t {
            continue;
        }
        for (me, other, direction) in [(s, t, "out"), (t, s, "in")] {
            let r = Relation {
                kind: e.kind.clone(),
                direction: direction.into(),
                other_title: papers[other].title.clone(),
                other_id: None,
                other_url: papers[other].url.clone(),
                other_snark_express_id: papers[other].snark_express_id,
                evidence: e.evidence.clone(),
                note: e.note.clone(),
                by: e.by.clone(),
                at: e.at.clone(),
            };
            papers[me].relations.push(r);
        }
    }
    let rank = |k: &str| ["breaks", "fixes", "supersedes", "improves", "implements"].iter().position(|x| *x == k);
    for p in papers {
        p.relations.sort_by_key(|r| (r.direction != "in", rank(&r.kind).unwrap_or(9)));
    }
}

// ----------------------------------------------------- tags, open questions

fn tags_from(v: &Value) -> Option<Vec<Tag>> {
    Some(
        v.as_array()?
            .iter()
            .filter_map(|t| {
                Some(Tag {
                    name: text(&t["name"])?,
                    label: text(&t["label"]),
                    parents: strings(&t["parents"]),
                    aliases: strings(&t["aliases"]),
                })
            })
            .collect(),
    )
}

fn concerns_from(v: &Value) -> Option<Vec<Concern>> {
    Some(
        v["concerns"]
            .as_array()?
            .iter()
            .filter_map(|c| {
                Some(Concern {
                    paper: c["paper"]["id"].as_u64()?,
                    comment: c["comment_id"].as_u64()?,
                    kind: text(&c["kind"])?,
                    anchor: text(&c["anchor"]),
                    text: text(&c["content"]).unwrap_or_default(),
                    by: text(&c["username"]),
                    at: text(&c["created_at"]).unwrap_or_default(),
                })
            })
            .collect(),
    )
}

fn comments_from(v: &Value) -> Vec<Comment> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|c| {
                    Some(Comment {
                        id: c["id"].as_u64()?,
                        by: text(&c["username"]).unwrap_or_default(),
                        at: text(&c["created_at"]).unwrap_or_default(),
                        text: text(&c["content"]).unwrap_or_default(),
                        kind: text(&c["kind"]),
                        anchor: text(&c["anchor"]),
                        deleted: c["deleted"].as_u64().unwrap_or(0) != 0,
                        replies: comments_from(&c["replies"]),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The discussion of a paper, oldest thread first.
pub fn discussion(f: &dyn Fetcher, api: Option<&str>, id: u64) -> Result<Vec<Comment>, FetchError> {
    let origin = api.map(origin_of).unwrap_or_else(|| API.to_string());
    let mut c = Client { f, pace: Duration::from_millis(1), attempts: Vec::new() };
    let v = c.json(&format!("{origin}/api/papers/{id}/comments"))?;
    if v.is_array() {
        Ok(comments_from(&v))
    } else {
        Err(FetchError::Other { detail: "not a list of comments".into() })
    }
}

// ---------------------------------------------------------------------- sync

/// Syncs any paper site: SNARK Express through its API, others by feed
/// discovery.
pub fn sync_any(f: &dyn Fetcher, url: &str, api: Option<&str>, opts: &SyncOptions) -> SiteSync {
    if is_snark_express(url) { sync(f, url, api, opts) } else { sync_site(f, url, opts) }
}

/// Reads the whole database. `url` may be the site or the API itself; `api`
/// overrides the API's address. When no API answers, falls back to the
/// site's feeds, which carry its latest papers.
pub fn sync(f: &dyn Fetcher, url: &str, api: Option<&str>, opts: &SyncOptions) -> SiteSync {
    let url = with_scheme(url);
    let direct = is_api_host(&host_of(&url)) || url.ends_with("/api");
    let site = if direct { SNARK_EXPRESS.to_string() } else { url.clone() };
    let explicit = api.map(String::from).or_else(|| direct.then(|| url.clone()));
    let mut c = Client { f, pace: opts.pace, attempts: Vec::new() };
    let (origin, first) = match first_page(&mut c, &site, explicit.as_deref()) {
        Ok(found) => found,
        Err(e) => {
            let mut attempts = c.attempts;
            if e.host_unreachable() && attempts.iter().all(|a| a.error.is_some()) {
                return SiteSync { reachable: false, attempts, ..SiteSync::new(&site, SOURCE) };
            }
            // Fall back to the RSS feeds and page links.
            let mut s = sync_site(f, &site, opts);
            attempts.append(&mut s.attempts);
            s.attempts = attempts;
            s.source = SOURCE.to_string();
            s.papers = s.papers.into_iter().map(paper_from_feed).collect();
            s.warnings.push(format!("the API could not be read ({e}); these are the papers of the site's feeds"));
            return s;
        }
    };

    // The list, page after page. A paper submitted meanwhile shifts the rest
    // down by one, so rows can repeat; they are counted once.
    let mut warnings = Vec::new();
    let total = first["pagination"]["total"].as_u64().unwrap_or(0) as usize;
    let mut rows: Vec<Value> = Vec::new();
    let mut seen: HashSet<u64> = HashSet::new();
    let mut offset = 0usize;
    let mut page = first;
    let mut ended = false;
    loop {
        let batch = page["papers"].as_array().cloned().unwrap_or_default();
        let served = batch.len();
        rows.extend(batch.into_iter().filter(|r| r["id"].as_u64().is_some_and(|id| seen.insert(id))));
        offset += served;
        if served == 0 || !page["pagination"]["hasMore"].as_bool().unwrap_or(false) {
            ended = true;
            break;
        }
        if rows.len() >= opts.max_papers {
            break;
        }
        page = match c.json(&list_url(&origin, offset)) {
            Ok(v) if is_list(&v) => v,
            Ok(_) => break,
            Err(e) => {
                warnings.push(format!("the list broke off after {} of {total} papers: {e}", rows.len()));
                break;
            }
        };
    }
    let (mut papers, goes_by) = fold(rows.iter().filter_map(paper_from_row).collect());
    // A database without a single paper is one that is being repaired, and no
    // reason to empty the library.
    let complete = ended && !papers.is_empty() && rows.len() >= total && papers.len() <= opts.max_papers;
    papers.truncate(opts.max_papers);
    if !complete && warnings.is_empty() {
        warnings.push(format!("{} of {total} papers were received", papers.len()));
    }

    let (edges, relations_complete) = relations(&mut c, &origin, &papers);
    attach(&mut papers, edges, &goes_by);
    if !relations_complete {
        warnings.push("what breaks, fixes or supersedes what could not all be read".into());
    }
    let tags = c.json(&format!("{origin}/api/papers/tags")).ok().as_ref().and_then(tags_from);
    if tags.is_none() {
        warnings.push("the tag taxonomy could not be read".into());
    }
    let mut concerns = c.json(&format!("{origin}/api/open-problems?limit=200")).ok().as_ref().and_then(concerns_from);
    match &mut concerns {
        Some(list) => {
            for x in list {
                x.paper = goes_by.get(&x.paper).copied().unwrap_or(x.paper);
            }
        }
        None => warnings.push("the open questions could not be read".into()),
    }
    SiteSync {
        endpoint: Some(format!("{origin}/api/papers")),
        format: Some(Format::Json),
        reachable: true,
        papers,
        attempts: c.attempts,
        curated: true,
        total: Some(total),
        complete,
        relations_complete,
        warnings,
        tags,
        concerns,
        ..SiteSync::new(&site, SOURCE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_the_csp() {
        let html = r#"<meta http-equiv="Content-Security-Policy" content="default-src 'self'; connect-src 'self' https://api.example.org https://tex.example.net; worker-src 'self'">"#;
        assert_eq!(csp_connect_origins(html), vec!["https://api.example.org", "https://tex.example.net"]);
        assert!(csp_connect_origins("<html></html>").is_empty());
    }

    #[test]
    fn knows_its_addresses() {
        for u in [
            "https://news.snark.express/",
            "snark.express",
            "https://snarkexpress.up.railway.app/api",
            "https://ab12cd.snarkexpress.pages.dev",
        ] {
            assert!(is_snark_express(u), "{u}");
        }
        assert!(!is_snark_express("https://example.org"));
        assert!(!is_snark_express("https://snark.express.example.org"));
        assert_eq!(origin_of("snarkexpress.up.railway.app/api/"), API);
        assert_eq!(origin_of("http://localhost:3001"), "http://localhost:3001");
    }

    #[test]
    fn rows_become_papers() {
        let p = paper_from_row(&json!({
            "id": 7, "title": "HyperNova: Recursive arguments for customizable constraint systems",
            "url": "https://eprint.iacr.org/2023/573", "abstract": "For $a < b$ and $c > d$.\n\nMore.",
            "bib_entry": "@misc{cryptoeprint:2023/573,\n  author = {Abhiram Kothapalli and Srinath Setty},\n  year = {2023}\n}",
            "authors": "Abhiram Kothapalli, Srinath Setty", "published_date": null, "conference": "",
            "created_at": "2025-05-01T10:00:00Z", "vote_count": 2, "comment_count": 3,
            "last_comment_at": "2025-06-01T10:00:00Z", "incoming_relations": ["improves"], "tags": ["folding"]
        }))
        .unwrap();
        assert_eq!(p.id, "eprint:2023/573");
        assert_eq!(p.summary, "For $a < b$ and $c > d$.\n\nMore.");
        // The year of the paper, not of its submission to the site.
        assert_eq!(p.date.as_deref(), Some("2023"));
        assert_eq!(p.added.as_deref(), Some("2025-05-01T10:00:00Z"));
        assert_eq!((p.votes, p.comments), (Some(2), Some(3)));
        assert_eq!(p.venue, None);
        assert!(p.bibtex.unwrap().starts_with("@misc{cryptoeprint:2023/573"));
        // An empty title or id is no paper.
        assert!(paper_from_row(&json!({ "id": 1, "title": " " })).is_none());
        let local = paper_from_row(&json!({ "id": 8, "title": "A note without a link" })).unwrap();
        assert_eq!(local.url.as_deref(), Some("https://news.snark.express/paper/8"));
    }

    /// The site's feed puts everything into the description.
    #[test]
    fn feed_items_become_papers() {
        let feed = r#"<?xml version="1.0"?><rss version="2.0"><channel><title>SNARK Express</title><item>
            <title>Folding for the Rest of Us</title><link>https://news.snark.express/paper/41</link>
            <guid isPermaLink="true">https://news.snark.express/paper/41</guid>
            <pubDate>Tue, 02 Dec 2025 10:00:00 GMT</pubDate>
            <description><![CDATA[ <p><strong>Authors:</strong> Ann Lee, Bob Ray</p>
              <p><strong>Abstract:</strong> Folding schemes. For $a &lt; b$.</p>
              <p><strong>Published:</strong> 2024-11-05</p>
              <p><strong>Original:</strong> <a href="https://eprint.iacr.org/2024/1800">https://eprint.iacr.org/2024/1800</a></p>
              <p><strong>Submitted by:</strong> ann</p> <p><strong>Votes:</strong> 3</p> ]]></description>
            <category>folding</category></item></channel></rss>"#;
        let parsed = crate::parse_document(feed, Some("application/rss+xml"), "https://news.snark.express/f", SOURCE);
        let p = paper_from_feed(parsed.papers[0].clone());
        assert_eq!(p.id, "eprint:2024/1800");
        assert_eq!(p.snark_express_id, Some(41));
        assert_eq!(p.authors, vec!["Ann Lee", "Bob Ray"]);
        assert_eq!(p.summary, "Folding schemes. For $a < b$.");
        assert_eq!(p.date.as_deref(), Some("2024-11-05"));
        assert_eq!(p.url.as_deref(), Some("https://eprint.iacr.org/2024/1800"));
        assert_eq!(p.tags, vec!["folding"]);
        assert!(p.added.is_none(), "a feed item is not the site's record");
    }

    #[test]
    fn replays_the_relation_log() {
        let e = |id: u64, action: &str, rel: u64, s: u64, k: &str, t: u64, who: Value| {
            json!({ "id": id, "action": action, "relation": rel, "source": s, "kind": k, "target": t,
                    "evidence": "https://e.org", "note": null, "username": who, "created_at": "2025-01-01T00:00:00Z" })
        };
        // Newest first, as the API serves it.
        let log = [
            e(7, "restore", 3, 5, "fixes", 1, Value::Null),
            e(6, "revoke", 3, 5, "fixes", 1, Value::Null),
            e(5, "revoke", 2, 4, "breaks", 1, Value::Null),
            e(4, "withdraw", 1, 2, "breaks", 1, json!("ann")),
            e(3, "add", 3, 5, "fixes", 1, json!("bob")),
            e(2, "add", 2, 4, "breaks", 1, json!("mallory")),
            e(1, "add", 1, 2, "breaks", 1, json!("ann")),
        ];
        let standing = replay(&log);
        assert_eq!(standing.len(), 1);
        assert_eq!((standing[0].source, standing[0].kind.as_str(), standing[0].target), (5, "fixes", 1));
        assert_eq!(standing[0].by.as_deref(), Some("bob"), "who recorded it survives a restoration");
    }

    #[test]
    fn duplicates_are_one_paper() {
        let p = |n: u64, votes: i64, tag: &str| {
            Paper {
                title: "The same paper".into(),
                url: Some("https://eprint.iacr.org/2020/1".into()),
                snark_express_id: Some(n),
                votes: Some(votes),
                comments: Some(1),
                tags: vec![tag.into()],
                ..Paper::default()
            }
            .finish()
        };
        let (out, goes_by) = fold(vec![p(30, 5, "b"), p(10, 1, "a"), p(20, 2, "c")]);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].snark_express_id, Some(10));
        assert_eq!(out[0].votes, Some(5));
        assert_eq!(out[0].comments, Some(3));
        assert_eq!(out[0].tags, vec!["a", "b", "c"]);
        for n in [10, 20, 30] {
            assert_eq!(goes_by[&n], 10);
        }
    }

    #[test]
    fn comments_nest() {
        let v = json!([{ "id": 1, "username": "ann", "created_at": "2025-01-01T00:00:00Z", "content": "Why?",
            "kind": "question", "anchor": "Lemma 4.2", "deleted": 0,
            "replies": [{ "id": 2, "username": "bob", "created_at": "2025-01-02T00:00:00Z", "content": "Because.",
                          "kind": null, "anchor": null, "deleted": 1, "replies": [] }] }]);
        let c = comments_from(&v);
        assert_eq!(c[0].anchor.as_deref(), Some("Lemma 4.2"));
        assert!(c[0].replies[0].deleted && c[0].replies[0].kind.is_none());
    }
}
