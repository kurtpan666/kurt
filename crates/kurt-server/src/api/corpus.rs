//! The paper corpus: search, sync with news.snark.express, import, topics.

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, header};
use kurt_corpus::{AREAS, Corpus, SearchQuery, SyncOptions};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::Shared;
use crate::error::{ApiError, ApiResult, blocking};

pub async fn stats(State(s): State<Shared>) -> ApiResult<Value> {
    let c = s.corpus.read().map_err(ApiError::internal)?;
    Ok(Json(json!({
        "stats": c.stats(&s.kb),
        "areas": AREAS,
        "default_url": s.config.corpus_url,
        "syncs": c.syncs.iter().rev().take(10).collect::<Vec<_>>(),
    })))
}

pub async fn search(State(s): State<Shared>, Query(q): Query<SearchQuery>) -> ApiResult<Value> {
    let c = s.corpus.read().map_err(ApiError::internal)?;
    Ok(Json(json!(c.search(Some(&s.kb), &q))))
}

#[derive(Debug, Deserialize)]
pub struct IdQuery {
    id: String,
}

pub async fn paper(State(s): State<Shared>, Query(q): Query<IdQuery>) -> ApiResult<Value> {
    let c = s.corpus.read().map_err(ApiError::internal)?;
    let p = c.get(&q.id).cloned().ok_or_else(|| ApiError::NotFound(format!("no corpus paper `{}`", q.id)))?;
    let related = c.related(&q.id, 8);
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
    let analyzed = s.papers.by_corpus_id(&q.id).map(|e| e.id);
    Ok(Json(json!({
        "paper": p,
        "topics": topics,
        "related": related,
        "facts": facts,
        "reference": reference,
        "analyzed": analyzed,
    })))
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
    /// Fill in abstracts from arXiv and ePrint landing pages.
    #[serde(default)]
    enrich: bool,
    #[serde(default)]
    max_pages: Option<usize>,
}

pub async fn sync(State(s): State<Shared>, Json(b): Json<SyncBody>) -> ApiResult<Value> {
    let url = b.url.clone().filter(|u| !u.trim().is_empty()).unwrap_or_else(|| s.config.corpus_url.clone());
    let timeout = s.config.fetch_timeout;
    blocking(move || {
        let f = kurt_corpus::default_fetcher(timeout);
        let opts = SyncOptions { max_pages: b.max_pages.unwrap_or(5).min(50), ..SyncOptions::default() };
        // Network first, without holding the corpus lock.
        let mut site =
            kurt_corpus::snarkexpress::sync_any(f.as_ref(), &url, s.config.snark_express_api.as_deref(), &opts);
        let enrich = if b.enrich && !site.papers.is_empty() {
            Some(kurt_corpus::enrich(f.as_ref(), &mut site.papers, 200, std::time::Duration::from_millis(300)))
        } else {
            None
        };
        let summary = site.summary();
        let mut c = s.corpus.write().map_err(ApiError::internal)?;
        let stats = c.merge(site.papers.clone());
        c.annotate(&s.kb);
        c.syncs.push(kurt_corpus::SyncRecord {
            at: chrono::Utc::now().to_rfc3339(),
            source: site.source.clone(),
            base: site.base.clone(),
            endpoint: site.endpoint.clone(),
            received: site.papers.len(),
            added: stats.added,
            updated: stats.updated,
            error: site.papers.is_empty().then(|| summary.clone()),
        });
        c.save(&s.corpus_path).map_err(ApiError::internal)?;
        let received = site.papers.len();
        site.papers.clear();
        Ok(Json(json!({
            "summary": summary,
            "site": site,
            "received": received,
            "merge": stats,
            "enrich": enrich,
            "total": c.len(),
        })))
    })
    .await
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
        let mut c = s.corpus.write().map_err(ApiError::internal)?;
        let (parsed, stats) = c.import(&s.kb, &text, ct.as_deref(), &name);
        c.save(&s.corpus_path).map_err(ApiError::internal)?;
        Ok(Json(json!({ "format": parsed.format, "received": parsed.papers.len(), "merge": stats, "total": c.len() })))
    })
    .await
}

/// Rebuilds the corpus from the knowledge base's bibliography, keeping
/// nothing else.
pub async fn reset(State(s): State<Shared>) -> ApiResult<Value> {
    let mut c = s.corpus.write().map_err(ApiError::internal)?;
    *c = Corpus::seed(&s.kb);
    c.save(&s.corpus_path).map_err(ApiError::internal)?;
    Ok(Json(json!({ "total": c.len() })))
}
