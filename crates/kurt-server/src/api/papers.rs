//! Papers: upload or fetch a PDF, analyse it, serve it to the reader.

use axum::Json;
use axum::body::{Body, Bytes};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::Shared;
use crate::error::{ApiError, ApiResult, blocking};
use crate::layout::dep_layout;

pub async fn list(State(s): State<Shared>) -> ApiResult<Value> {
    Ok(Json(json!(s.papers.list())))
}

/// Analyses PDF bytes and stores them.
fn ingest(
    s: &Shared,
    bytes: &[u8],
    filename: &str,
    source_url: Option<String>,
    corpus_id: Option<String>,
) -> Result<Value, ApiError> {
    let text = kurt_paper::extract(bytes).map_err(ApiError::bad)?;
    let id = kurt_paper::paper_id(bytes);
    let analysis = kurt_paper::analyze(&s.kb, &text, &id);
    let entry = s.papers.put(bytes, &analysis, filename, source_url, corpus_id).map_err(ApiError::internal)?;
    let graph = dep_layout(&analysis.graph);
    Ok(json!({ "entry": entry, "analysis": analysis, "graph_layout": graph }))
}

/// Decodes `%XX` escapes (the interface percent-encodes file names, since
/// header values must be ASCII).
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16)
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `POST /api/papers` with the PDF as the request body; the file name in
/// `X-Filename`.
pub async fn upload(State(s): State<Shared>, headers: HeaderMap, body: Bytes) -> ApiResult<Value> {
    if body.is_empty() {
        return Err(ApiError::BadRequest("empty upload".into()));
    }
    let filename = headers
        .get("x-filename")
        .and_then(|v| v.to_str().ok())
        .map(percent_decode)
        .unwrap_or_else(|| "paper.pdf".into());
    blocking(move || ingest(&s, &body, &filename, None, None).map(Json)).await
}

/// The synthetic example paper shipped with Kurt (one of its theorems is
/// deliberately false, so the critique has something to find).
const EXAMPLE_PAPER: &[u8] = include_bytes!("../../../../examples/papers/toy_paper.pdf");

pub async fn example(State(s): State<Shared>) -> ApiResult<Value> {
    blocking(move || ingest(&s, EXAMPLE_PAPER, "toy_paper.pdf", None, None).map(Json)).await
}

#[derive(Debug, Deserialize)]
pub struct FetchBody {
    #[serde(default)]
    url: Option<String>,
    /// A corpus paper; its PDF link is used.
    #[serde(default)]
    corpus_id: Option<String>,
}

pub async fn fetch(State(s): State<Shared>, Json(b): Json<FetchBody>) -> ApiResult<Value> {
    let url = match (&b.url, &b.corpus_id) {
        (Some(u), _) => u.clone(),
        (None, Some(id)) => {
            let c = s.corpus.read().map_err(ApiError::internal)?;
            let p = c.get(id).ok_or_else(|| ApiError::NotFound(format!("no corpus paper `{id}`")))?;
            p.pdf_url.clone().ok_or_else(|| ApiError::BadRequest(format!("no PDF link is known for `{id}`")))?
        }
        _ => return Err(ApiError::BadRequest("give `url` or `corpus_id`".into())),
    };
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err(ApiError::BadRequest("only http(s) URLs can be fetched".into()));
    }
    let timeout = s.config.fetch_timeout;
    blocking(move || {
        let f = kurt_corpus::default_fetcher(timeout);
        let bytes = kurt_corpus::download_pdf(f.as_ref(), &url).map_err(|e| {
            if e.host_unreachable() {
                ApiError::Unavailable(e.to_string())
            } else {
                ApiError::BadRequest(e.to_string())
            }
        })?;
        let name = url.rsplit('/').next().unwrap_or("paper.pdf").to_string();
        ingest(&s, &bytes, &name, Some(url), b.corpus_id).map(Json)
    })
    .await
}

pub async fn get(State(s): State<Shared>, Path(id): Path<String>) -> ApiResult<Value> {
    let entry = s.papers.entry(&id).ok_or_else(|| ApiError::NotFound(format!("no paper `{id}`")))?;
    let current = s.kb.stats().digest;
    let cached = s.papers.analysis(&id);
    let fresh = cached.as_ref().and_then(|a| a.get("kb_digest")).and_then(Value::as_str) == Some(current.as_str());
    let analysis = match (fresh, cached) {
        (true, Some(a)) => a,
        // The knowledge base changed since the analysis: redo it.
        _ => {
            let path =
                s.papers.pdf_path(&id).ok_or_else(|| ApiError::NotFound(format!("the PDF of `{id}` is missing")))?;
            let s2 = s.clone();
            blocking(move || {
                let bytes = std::fs::read(&path).map_err(ApiError::internal)?;
                let text = kurt_paper::extract(&bytes).map_err(ApiError::bad)?;
                let analysis = kurt_paper::analyze(&s2.kb, &text, &id);
                s2.papers.put_analysis(&analysis).map_err(ApiError::internal)?;
                serde_json::to_value(&analysis).map_err(ApiError::internal)
            })
            .await?
        }
    };
    let layout = analysis
        .get("graph")
        .cloned()
        .map(serde_json::from_value::<DepGraphIn>)
        .and_then(Result::ok)
        .map(|g| dep_layout(&g.into()));
    // The corpus record of the same paper, for its relations on SNARK Express.
    let corpus = {
        let c = s.corpus.read().map_err(ApiError::internal)?;
        let by_id = entry.corpus_id.as_deref().and_then(|id| c.get(id));
        let key = kurt_corpus::normalize::title_key(&entry.title);
        by_id
            .or_else(|| {
                (key.len() >= 24)
                    .then(|| c.papers.iter().find(|p| kurt_corpus::normalize::title_key(&p.title) == key))
                    .flatten()
            })
            .cloned()
    };
    Ok(Json(json!({ "entry": entry, "analysis": analysis, "graph_layout": layout, "corpus": corpus })))
}

/// A deserializable mirror of the dependency graph.
#[derive(Debug, Deserialize)]
struct DepGraphIn {
    nodes: Vec<DepNodeIn>,
    edges: Vec<DepEdgeIn>,
}

#[derive(Debug, Deserialize)]
struct DepNodeIn {
    id: String,
    label: String,
    kind: String,
    page: usize,
    proved: bool,
}

#[derive(Debug, Deserialize)]
struct DepEdgeIn {
    from: String,
    to: String,
}

impl From<DepGraphIn> for kurt_paper::DepGraph {
    fn from(g: DepGraphIn) -> Self {
        kurt_paper::DepGraph {
            nodes: g
                .nodes
                .into_iter()
                .map(|n| kurt_paper::DepNode { id: n.id, label: n.label, kind: n.kind, page: n.page, proved: n.proved })
                .collect(),
            edges: g.edges.into_iter().map(|e| kurt_paper::DepEdge { from: e.from, to: e.to }).collect(),
        }
    }
}

pub async fn pdf(State(s): State<Shared>, Path(id): Path<String>) -> Result<Response, ApiError> {
    let path = s.papers.pdf_path(&id).ok_or_else(|| ApiError::NotFound(format!("no paper `{id}`")))?;
    let bytes = tokio::fs::read(&path).await.map_err(ApiError::internal)?;
    Ok((
        StatusCode::OK,
        [(header::CONTENT_TYPE, "application/pdf"), (header::CACHE_CONTROL, "private, max-age=3600")],
        Body::from(bytes),
    )
        .into_response())
}

pub async fn remove(State(s): State<Shared>, Path(id): Path<String>) -> ApiResult<Value> {
    let existed = s.papers.remove(&id).map_err(ApiError::internal)?;
    if !existed {
        return Err(ApiError::NotFound(format!("no paper `{id}`")));
    }
    Ok(Json(json!({ "removed": id })))
}

#[derive(Debug, Deserialize)]
pub struct SnippetBody {
    text: String,
}

/// "Ask Kurt" about a passage selected in the reader.
pub async fn snippet(State(s): State<Shared>, Json(b): Json<SnippetBody>) -> ApiResult<Value> {
    if b.text.len() > 20_000 {
        return Err(ApiError::BadRequest("the selection is too long (20 000 characters at most)".into()));
    }
    let kb = s.kb.clone();
    blocking(move || {
        let analysis = kurt_paper::analyze_snippet(&kb, &b.text);
        let interpretation = kurt_kb::nl::interpret(&kb, &b.text);
        Ok(Json(json!({ "analysis": analysis, "interpretation": interpretation })))
    })
    .await
}
