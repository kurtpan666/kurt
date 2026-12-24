//! The library: the papers of news.snark.express, kept in step with the
//! site, and what can be done with them.

use std::collections::HashMap;
use std::time::{Duration, SystemTime};

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, header};
use kurt_corpus::snarkexpress::{self, paper_page};
use kurt_corpus::{AREAS, Comment, Concern, Corpus, Hit, OpenConcern, Paper, SearchQuery, SyncOptions, bibtex};
use kurt_tex::readable;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::Shared;
use crate::error::{ApiError, ApiResult, blocking};

pub async fn stats(State(s): State<Shared>) -> ApiResult<Value> {
    let c = s.corpus.read().map_err(ApiError::internal)?;
    let from_site = c.papers.iter().filter(|p| p.added.is_some()).count();
    Ok(Json(json!({
        "stats": c.stats(&s.kb),
        "areas": AREAS,
        "default_url": s.config.corpus_url,
        "syncs": c.syncs.iter().rev().take(10).collect::<Vec<_>>(),
        "from_site": from_site,
        "last_good": c.syncs.iter().rev().find(|r| r.error.is_none()).map(|r| &r.at),
    })))
}

/// A paper as the interface shows it, with the LaTeX of its texts made
/// readable. Its entry in a bibliography is made from the original.
pub(super) fn shown(p: &Paper) -> Paper {
    let mut p = p.clone();
    p.title = readable(&p.title);
    p.summary = readable(&p.summary);
    for r in &mut p.relations {
        r.other_title = readable(&r.other_title);
        r.note = r.note.as_deref().map(readable);
    }
    p
}

/// Search results as the interface shows them, with the file of each paper
/// that is in the workspace.
pub(super) fn shown_hits(hits: &[Hit], files: &HashMap<String, String>) -> Vec<Value> {
    hits.iter()
        .map(|h| {
            json!({
                "paper": shown(&h.paper),
                "score": h.score,
                "snippet": readable(&h.snippet),
                "matched": h.matched,
                "file": files.get(&h.paper.id),
            })
        })
        .collect()
}

pub async fn search(State(s): State<Shared>, Query(mut q): Query<SearchQuery>) -> ApiResult<Value> {
    let files = s.downloads.all_in(&s.workspace);
    q.here = files.keys().cloned().collect();
    let c = s.corpus.read().map_err(ApiError::internal)?;
    let r = c.search(Some(&s.kb), &q);
    Ok(Json(json!({
        "total": r.total,
        "hits": shown_hits(&r.hits, &files),
        "concepts": r.concepts,
        "facets": r.facets,
    })))
}

#[derive(Debug, Deserialize)]
pub struct IdQuery {
    id: String,
}

pub async fn paper(State(s): State<Shared>, Query(q): Query<IdQuery>) -> ApiResult<Value> {
    blocking(move || {
        let c = s.corpus.read().map_err(ApiError::internal)?;
        let p = c.get(&q.id).cloned().ok_or_else(|| ApiError::NotFound(format!("no corpus paper `{}`", q.id)))?;
        let related = shown_hits(&c.related(&p.id, 8), &HashMap::new());
        let facts = p.kb_ref.as_deref().map(|k| kurt_corpus::topics::facts_citing(&s.kb, k)).unwrap_or_default();
        let reference = p
            .kb_ref
            .as_deref()
            .and_then(|k| s.kb.reference(k))
            .map(|r| json!({ "citation": r.citation(), "links": r.links() }));
        let topics: Vec<Value> = p
            .topics
            .iter()
            .map(|t| json!({ "id": t, "name": s.kb.concept(t).map(|c| c.name.clone()).unwrap_or_else(|| t.clone()) }))
            .collect();
        let tags: Vec<Value> = p
            .tags
            .iter()
            .map(|t| json!({ "name": t, "label": c.tags.iter().find(|x| &x.name == t).and_then(|x| x.label.clone()) }))
            .collect();
        let concerns: Vec<_> = c.concerns.iter().filter(|x| Some(x.paper) == p.snark_express_id).map(asked).collect();
        drop(c);
        let key = bibtex::suggest_key(&p, |_| false);
        Ok(Json(json!({
            "topics": topics,
            "tags": tags,
            "related": related,
            "facts": facts,
            "reference": reference,
            "concerns": concerns,
            "cite": { "key": key, "bibtex": bibtex::entry(&p, &key) },
            "page": p.snark_express_id.map(paper_page),
            "file": s.downloads.copy_in(&s.workspace, &p.id),
            "paper": shown(&p),
        })))
    })
    .await
}

/// A question or a doubt as the interface shows it.
fn asked(c: &Concern) -> Concern {
    Concern { text: readable(&c.text), ..c.clone() }
}

/// A discussion as the interface shows it.
fn said(c: Comment) -> Comment {
    Comment { text: readable(&c.text), replies: c.replies.into_iter().map(said).collect(), ..c }
}

/// The paper named by a link, an ePrint number, an arXiv identifier or a
/// page of SNARK Express.
pub async fn resolve(State(s): State<Shared>, Query(q): Query<IdQuery>) -> ApiResult<Value> {
    let c = s.corpus.read().map_err(ApiError::internal)?;
    Ok(Json(json!({ "id": c.resolve(&q.id).map(|p| p.id.clone()) })))
}

/// The discussion of a paper on SNARK Express, read when it is opened. The
/// last copy stays readable without a connection.
pub async fn comments(State(s): State<Shared>, Query(q): Query<IdQuery>) -> ApiResult<Value> {
    let (n, page) = {
        let c = s.corpus.read().map_err(ApiError::internal)?;
        let p = c.get(&q.id).ok_or_else(|| ApiError::NotFound(format!("no corpus paper `{}`", q.id)))?;
        match p.snark_express_id {
            Some(n) => (n, paper_page(n)),
            None => return Ok(Json(json!({ "comments": [], "page": null }))),
        }
    };
    blocking(move || {
        let dir = s.config.data_dir.join("cache").join("comments");
        let file = dir.join(format!("{n}.json"));
        let f = kurt_corpus::default_fetcher(s.config.fetch_timeout.min(Duration::from_secs(12)));
        match snarkexpress::discussion(f.as_ref(), s.config.snark_express_api.as_deref(), n) {
            Ok(comments) => {
                let comments: Vec<Comment> = comments.into_iter().map(said).collect();
                let v = json!({ "comments": comments, "page": page, "read_at": now() });
                if std::fs::create_dir_all(&dir).is_ok() {
                    let _ = std::fs::write(&file, v.to_string());
                }
                Ok(Json(v))
            }
            Err(e) => {
                let kept = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
                let mut v = kept.ok_or_else(|| ApiError::Unavailable(e.to_string()))?;
                v["error"] = json!(e.to_string());
                Ok(Json(v))
            }
        }
    })
    .await
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

#[derive(Debug, Deserialize)]
pub struct OpenQuery {
    #[serde(default)]
    tag: Option<String>,
}

/// Papers broken and not repaired, and questions nobody has answered.
pub async fn open_problems(State(s): State<Shared>, Query(q): Query<OpenQuery>) -> ApiResult<Value> {
    let c = s.corpus.read().map_err(ApiError::internal)?;
    let mut open = c.open_problems(q.tag.as_deref().filter(|t| !t.is_empty()));
    open.broken = open.broken.iter().map(shown).collect();
    for x in &mut open.concerns {
        *x = OpenConcern { concern: asked(&x.concern), paper: shown(&x.paper) };
    }
    Ok(Json(json!(open)))
}

#[derive(Debug, Deserialize)]
pub struct TopicQuery {
    #[serde(default)]
    limit: Option<usize>,
}

pub async fn topic(
    State(s): State<Shared>,
    Path(concept): Path<String>,
    Query(q): Query<TopicQuery>,
) -> ApiResult<Value> {
    let c = s.corpus.read().map_err(ApiError::internal)?;
    let r = c
        .topic_report(&s.kb, &concept, q.limit.unwrap_or(50).min(500))
        .ok_or_else(|| ApiError::NotFound(format!("no concept `{concept}`")))?;
    Ok(Json(json!(r)))
}

#[derive(Debug, Deserialize, Default)]
pub struct SyncBody {
    #[serde(default)]
    url: Option<String>,
    /// Sync only when the last complete sync is older than this many
    /// seconds.
    #[serde(default)]
    max_age: Option<u64>,
    /// Fill in abstracts from arXiv and ePrint landing pages.
    #[serde(default)]
    enrich: bool,
    #[serde(default)]
    max_pages: Option<usize>,
}

pub async fn sync(State(s): State<Shared>, Json(b): Json<SyncBody>) -> ApiResult<Value> {
    let url = b.url.clone().filter(|u| !u.trim().is_empty()).unwrap_or_else(|| s.config.corpus_url.clone());
    blocking(move || {
        // One at a time: a second window asking for the same waits, and
        // then finds that nothing is due.
        let mut changing = s.changing.lock().map_err(ApiError::internal)?;
        catch_up(&s, &mut changing)?;
        if let Some(age) = b.max_age {
            let c = s.corpus.read().map_err(ApiError::internal)?;
            if !c.due(&url, Duration::from_secs(age)) {
                return Ok(Json(json!({ "skipped": true, "total": c.len(), "last_sync": c.syncs.last() })));
            }
        }
        let f = kurt_corpus::default_fetcher(s.config.fetch_timeout);
        let opts = SyncOptions { max_pages: b.max_pages.unwrap_or(5).min(50), ..SyncOptions::default() };
        let mut site = snarkexpress::sync_any(f.as_ref(), &url, s.config.snark_express_api.as_deref(), &opts);
        let enrich = (b.enrich && !site.papers.is_empty())
            .then(|| kurt_corpus::enrich(f.as_ref(), &mut site.papers, 200, Duration::from_millis(300)));
        let (stats, total) = change(&s, &mut changing, |c| c.apply(&s.kb, &site))?;
        let received = site.papers.len();
        let (summary, problem) = (site.summary(), site.problem());
        site.papers.clear();
        Ok(Json(json!({
            "summary": summary,
            "problem": problem,
            "site": site,
            "received": received,
            "merge": stats,
            "enrich": enrich,
            "total": total,
        })))
    })
    .await
}

/// Takes in what another process, such as the `kurt` command, wrote to the
/// corpus file since this one read or wrote it.
fn catch_up(s: &Shared, known: &mut Option<SystemTime>) -> Result<(), ApiError> {
    let now = crate::modified(&s.corpus_path);
    if now.is_some() && now != *known {
        // A file that cannot be read stays for the next save to replace.
        match Corpus::open(&s.corpus_path, &s.kb) {
            Ok(c) => *s.corpus.write().map_err(ApiError::internal)? = c,
            Err(e) => tracing::warn!("the corpus was changed by another process and cannot be read: {e}"),
        }
        *known = now;
    }
    Ok(())
}

/// Changes a copy of the corpus, saves it and puts it in place, so that
/// readers never wait. The caller holds `changing`.
fn change<T>(
    s: &Shared,
    known: &mut Option<SystemTime>,
    f: impl FnOnce(&mut Corpus) -> T,
) -> Result<(T, usize), ApiError> {
    catch_up(s, known)?;
    let mut next = s.corpus.read().map_err(ApiError::internal)?.clone();
    let out = f(&mut next);
    next.save(&s.corpus_path).map_err(ApiError::internal)?;
    *known = crate::modified(&s.corpus_path);
    let total = next.len();
    *s.corpus.write().map_err(ApiError::internal)? = next;
    Ok((out, total))
}

#[derive(Debug, Deserialize)]
pub struct ImportQuery {
    #[serde(default)]
    name: Option<String>,
}

/// Imports a feed, API response or page the user saved, for when the site
/// cannot be reached from where Kurt runs.
pub async fn import(
    State(s): State<Shared>,
    Query(q): Query<ImportQuery>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Value> {
    let text = String::from_utf8_lossy(&body).into_owned();
    let ct = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).map(String::from);
    let name = q.name.unwrap_or_else(|| "upload".into());
    blocking(move || {
        let mut changing = s.changing.lock().map_err(ApiError::internal)?;
        let ((parsed, stats), total) = change(&s, &mut changing, |c| c.import(&s.kb, &text, ct.as_deref(), &name))?;
        Ok(Json(json!({ "format": parsed.format, "received": parsed.papers.len(), "merge": stats, "total": total })))
    })
    .await
}

/// Rebuilds the corpus from the knowledge base's bibliography, keeping
/// nothing else.
pub async fn reset(State(s): State<Shared>) -> ApiResult<Value> {
    blocking(move || {
        let mut changing = s.changing.lock().map_err(ApiError::internal)?;
        let ((), total) = change(&s, &mut changing, |c| *c = Corpus::seed(&s.kb))?;
        Ok(Json(json!({ "total": total })))
    })
    .await
}
