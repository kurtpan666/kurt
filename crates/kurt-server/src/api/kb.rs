//! Knowledge base, questions, proofs and certificates.

use axum::Json;
use axum::extract::{Path, Query, State};
use kurt_formal::Target;
use kurt_kb::{Kind, nl, reason};
use kurt_kernel::Certificate;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::Shared;
use crate::error::{ApiError, ApiResult, blocking};
use crate::layout::{ProofGraph, proof_graph};

pub async fn status(State(s): State<Shared>) -> ApiResult<Value> {
    let kb_stats = s.kb.stats();
    let (papers, last_sync) = {
        let c = s.corpus.read().map_err(ApiError::internal)?;
        (c.len(), c.syncs.last().cloned())
    };
    let tools = s.tools.lock().map_err(ApiError::internal)?.as_ref().map(|t| t.iter().filter(|x| x.available).count());
    Ok(Json(json!({
        "name": "Kurt",
        "version": env!("CARGO_PKG_VERSION"),
        "kb": kb_stats,
        "corpus": { "papers": papers, "last_sync": last_sync, "url": s.config.corpus_url },
        "papers": s.papers.list().len(),
        "pdftotext": kurt_paper::has_pdftotext(),
        "tools_available": tools,
        "oracle": crate::api::oracle_status(&s),
        "data_dir": s.config.data_dir.display().to_string(),
    })))
}

#[derive(Debug, Deserialize)]
pub struct ConceptQuery {
    kind: Option<String>,
    q: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ConceptBrief {
    id: String,
    name: String,
    kind: Kind,
    tags: Vec<String>,
    summary: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    world: Option<String>,
    aliases: Vec<String>,
}

pub async fn concepts(State(s): State<Shared>, Query(q): Query<ConceptQuery>) -> ApiResult<Vec<ConceptBrief>> {
    let needle = q.q.unwrap_or_default().to_lowercase();
    let out =
        s.kb.concepts()
            .iter()
            .filter(|c| q.kind.as_deref().is_none_or(|k| c.kind.as_str() == k))
            .filter(|c| {
                needle.is_empty()
                    || c.id.contains(&needle)
                    || c.name.to_lowercase().contains(&needle)
                    || c.aliases.iter().chain(c.acronyms.iter()).any(|a| a.to_lowercase().contains(&needle))
            })
            .map(|c| ConceptBrief {
                id: c.id.clone(),
                name: c.name.clone(),
                kind: c.kind,
                tags: c.tags.clone(),
                summary: c.summary.clone(),
                world: c.world.clone(),
                aliases: c.aliases.iter().chain(c.acronyms.iter()).cloned().collect(),
            })
            .collect();
    Ok(Json(out))
}

pub async fn concept(State(s): State<Shared>, Path(id): Path<String>) -> ApiResult<Value> {
    let card =
        kurt_kb::maps::concept_card(&s.kb, &id).ok_or_else(|| ApiError::NotFound(format!("no concept `{id}`")))?;
    let report = s.corpus.read().map_err(ApiError::internal)?.topic_report(&s.kb, &id, 30);
    let areas = kurt_corpus::topics::concept_areas(&s.kb, &id);
    let refs: Vec<Value> = card
        .references
        .iter()
        .map(|r| json!({ "reference": r, "citation": r.citation(), "links": r.links() }))
        .collect();
    Ok(Json(json!({ "card": card, "references": refs, "areas": areas, "corpus": report })))
}

pub async fn reference(State(s): State<Shared>, Path(key): Path<String>) -> ApiResult<Value> {
    let r = s.kb.reference(&key).ok_or_else(|| ApiError::NotFound(format!("no reference `{key}`")))?;
    let facts = kurt_corpus::topics::facts_citing(&s.kb, &key);
    let paper = {
        let c = s.corpus.read().map_err(ApiError::internal)?;
        c.papers.iter().find(|p| p.kb_ref.as_deref() == Some(key.as_str())).cloned()
    };
    let cited_by: Vec<&str> = s.kb.concepts().iter().filter(|c| c.refs.contains(&key)).map(|c| c.id.as_str()).collect();
    Ok(Json(json!({
        "key": key,
        "reference": r,
        "citation": r.citation(),
        "links": r.links(),
        "facts": facts,
        "concepts": cited_by,
        "paper": paper,
    })))
}

pub async fn profiles(State(s): State<Shared>) -> ApiResult<Value> {
    Ok(Json(json!(s.kb.profiles())))
}

pub async fn lint(State(s): State<Shared>) -> ApiResult<Value> {
    let kb = s.kb.clone();
    let issues = blocking(move || Ok(kurt_kb::lint::lint(&kb))).await?;
    Ok(Json(json!(issues)))
}

#[derive(Debug, Deserialize)]
pub struct AskBody {
    question: String,
    #[serde(default)]
    hypotheses: Vec<String>,
    #[serde(default)]
    limit: Option<usize>,
}

/// A question in English or a Kurt Logic query, answered with
/// kernel-checked certificates.
pub async fn ask(State(s): State<Shared>, Json(b): Json<AskBody>) -> ApiResult<Value> {
    let kb = s.kb.clone();
    blocking(move || {
        let interp = nl::interpret(&kb, &b.question);
        let Some(query) = interp.query.clone() else {
            return Ok(Json(json!({ "interpretation": interp, "response": null })));
        };
        let mut hyps = b.hypotheses.clone();
        for h in &interp.hypotheses {
            if !hyps.contains(h) {
                hyps.push(h.clone());
            }
        }
        let resp = reason::ask(&kb, &query, &hyps, b.limit.unwrap_or(50)).map_err(ApiError::bad)?;
        Ok(Json(json!({ "interpretation": interp, "query": query, "hypotheses": hyps, "response": resp })))
    })
    .await
}

#[derive(Debug, Deserialize)]
pub struct CertBody {
    certificate: Certificate,
    #[serde(default)]
    target: Option<Target>,
}

pub async fn proof_graph_handler(State(s): State<Shared>, Json(b): Json<CertBody>) -> ApiResult<ProofGraph> {
    Ok(Json(proof_graph(&s.kb, &b.certificate)))
}

/// Re-checks a certificate with the kernel, e.g. one pasted by the user.
pub async fn check_certificate(State(s): State<Shared>, Json(b): Json<CertBody>) -> ApiResult<Value> {
    Ok(Json(match s.kb.check(&b.certificate) {
        Ok(c) => json!({ "verified": true, "checked": c, "citations": reason::citations_of(&s.kb, &b.certificate) }),
        Err(e) => json!({ "verified": false, "error": e.to_string() }),
    }))
}

pub async fn export_certificate(State(s): State<Shared>, Json(b): Json<CertBody>) -> ApiResult<Value> {
    let target = b.target.unwrap_or(Target::Coq);
    let text = kurt_formal::export_certificate(s.kb.theory(), &b.certificate, target).map_err(ApiError::bad)?;
    Ok(Json(json!({ "target": target, "tool": target.tool(), "file_name": target.file_name(), "text": text })))
}

/// Exports a certificate and has the proof assistant check it.
pub async fn run_certificate(State(s): State<Shared>, Json(b): Json<CertBody>) -> ApiResult<Value> {
    let target = b.target.unwrap_or(Target::Coq);
    let text = kurt_formal::export_certificate(s.kb.theory(), &b.certificate, target).map_err(ApiError::bad)?;
    let result = blocking(move || {
        kurt_formal::run_tool(
            target.tool(),
            &[(target.file_name().to_string(), text)],
            target.file_name(),
            std::time::Duration::from_secs(120),
        )
        .map_err(|e| match e {
            kurt_formal::RunError::NotInstalled(..) => ApiError::Unavailable(e.to_string()),
            other => ApiError::bad(other),
        })
    })
    .await?;
    Ok(Json(json!(result)))
}
