//! Knowledge base, questions, proofs and certificates.

use axum::Json;
use axum::extract::{Path, Query, State};
use kurt_formal::Target;
use kurt_kb::nl::{self, Intent};
use kurt_kb::{Concept, Kind, KnowledgeBase, Resolution, maps, reason, verdict};
use kurt_kernel::{Certificate, Term};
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
    // Tools are probed in the background; `null` until that is done.
    let tools: Option<Vec<String>> = s
        .tools
        .lock()
        .map_err(ApiError::internal)?
        .as_ref()
        .map(|t| t.iter().filter(|x| x.available).map(|x| x.id.clone()).collect());
    let engines = s.engines.get().map(|e| e.iter().map(|x| x.id).collect::<Vec<_>>());
    Ok(Json(json!({
        "name": "Kurt",
        "version": env!("CARGO_PKG_VERSION"),
        "kb": kb_stats,
        "workspace": { "root": s.workspace.root().display().to_string(), "name": s.workspace.name() },
        "corpus": { "papers": papers, "last_sync": last_sync, "url": s.config.corpus_url },
        "pdftotext": kurt_paper::has_pdftotext(),
        "tools": tools,
        "tex": engines,
        "oracle": crate::api::oracle_status(&s),
    })))
}

/// What the interface needs to recognise concepts in text on its own: every
/// surface form with its concept, and a line about each concept.
pub async fn lexicon(State(s): State<Shared>) -> ApiResult<Value> {
    let mut folded = serde_json::Map::new();
    let mut exact = serde_json::Map::new();
    for (text, id, case_sensitive) in s.kb.lexicon().surface_forms() {
        if case_sensitive {
            exact.insert(text.to_string(), json!(id));
        } else {
            folded.insert(text.to_string(), json!(id));
        }
    }
    let concepts: serde_json::Map<String, Value> =
        s.kb.concepts()
            .iter()
            .map(|c| (c.id.clone(), json!({ "name": c.name, "kind": c.kind, "summary": c.summary, "world": c.world })))
            .collect();
    Ok(Json(json!({ "digest": s.kb.theory().digest(), "folded": folded, "exact": exact, "concepts": concepts })))
}

/// Hypotheses as the interface shows them.
pub fn assumed(kb: &KnowledgeBase, hypotheses: &[Term]) -> Vec<Value> {
    hypotheses
        .iter()
        .map(|h| json!({ "atom": h.pretty(), "text": maps::render_fact(kb, h), "clause": maps::clause(kb, h) }))
        .collect()
}

#[derive(Debug, Deserialize)]
pub struct SearchQuery {
    q: String,
}

/// One search over concepts, references and corpus papers, for the omnibox.
/// What names a concept exactly (its ID, a link to it, its entry in another
/// system) comes first; a mistyped ID, or one no concept has, is said in
/// `note`.
pub async fn search(State(s): State<Shared>, Query(q): Query<SearchQuery>) -> ApiResult<Value> {
    let needle = q.q.trim().to_lowercase();
    if needle.is_empty() {
        return Ok(Json(json!({ "concepts": [], "papers": [] })));
    }
    let resolved = s.kb.resolve(&q.q);
    let (first, note): (Vec<&Concept>, Option<String>) = match &resolved {
        Resolution::Found { concept, by } => (vec![concept], by.note(concept)),
        Resolution::Retired { entry, successors } => {
            (successors.clone(), Some(kurt_kb::resolve::retired_sentence(entry, successors)))
        }
        Resolution::BadId { .. } | Resolution::NotGiven { .. } | Resolution::NotHeld { .. } => {
            (Vec::new(), resolved.failure(&q.q))
        }
        Resolution::Several(_) | Resolution::Unknown => (Vec::new(), None),
    };
    let rest = s.kb.search_concepts(&needle).into_iter().filter(|c| !first.contains(c));
    let concepts: Vec<Value> = first
        .iter()
        .copied()
        .chain(rest)
        .take(7)
        .map(|c| json!({ "id": c.id, "uid": c.uid, "name": c.name, "kind": c.kind, "summary": c.summary }))
        .collect();
    let papers = if needle.len() >= 3 {
        let c = s.corpus.read().map_err(ApiError::internal)?;
        let query = kurt_corpus::SearchQuery { q: q.q.clone(), limit: Some(6), ..Default::default() };
        let r = c.search(Some(&s.kb), &query);
        json!(super::corpus::shown_hits(&r.hits, &s.downloads.all_in(&s.workspace)))
    } else {
        json!([])
    };
    let mut out = json!({ "concepts": concepts, "papers": papers });
    if let Some(note) = note {
        out["note"] = json!(note);
    }
    Ok(Json(out))
}

#[derive(Debug, Deserialize)]
pub struct ConceptQuery {
    kind: Option<String>,
    q: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ConceptBrief {
    id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    uid: Option<String>,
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
                    || c.uid.as_deref().is_some_and(|u| u.eq_ignore_ascii_case(&needle))
                    || c.name.to_lowercase().contains(&needle)
                    || c.aliases.iter().chain(c.acronyms.iter()).any(|a| a.to_lowercase().contains(&needle))
            })
            .map(|c| ConceptBrief {
                id: c.id.clone(),
                uid: c.uid.clone(),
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

/// A concept, named by its symbol, its ID, a link to it, a symbol it went
/// by, its entry in another system, or its name. A retired ID answers what
/// became of its concept; a mistyped ID is a bad request, never taken for
/// another.
pub async fn concept(State(s): State<Shared>, Path(typed): Path<String>) -> ApiResult<Value> {
    let (c, note) = match s.kb.resolve(&typed) {
        Resolution::Found { concept, by } if by.is_exact() => (concept, by.note(concept)),
        Resolution::Retired { entry, successors } => {
            let after: Vec<Value> = successors
                .iter()
                .map(|c| json!({ "id": c.id, "uid": c.uid, "name": c.name, "kind": c.kind }))
                .collect();
            let said = kurt_kb::resolve::retired_sentence(entry, &successors);
            return Ok(Json(json!({ "retired": entry, "said": said, "successors": after })));
        }
        r @ Resolution::BadId { .. } => return Err(ApiError::BadRequest(r.failure(&typed).unwrap_or_default())),
        Resolution::Found { .. } | Resolution::Unknown => {
            return Err(ApiError::NotFound(format!("no concept `{}`", typed.trim())));
        }
        r => return Err(ApiError::NotFound(r.failure(&typed).unwrap_or_default())),
    };
    let id = c.id.clone();
    let card = kurt_kb::card::card(&s.kb, &id).ok_or_else(|| ApiError::NotFound(format!("no concept `{id}`")))?;
    let mut report = s.corpus.read().map_err(ApiError::internal)?.topic_report(&s.kb, &id, 30);
    for p in report.iter_mut().flat_map(|r| &mut r.papers) {
        *p = super::corpus::shown(p);
    }
    let areas = kurt_corpus::topics::concept_areas(&s.kb, &id);
    let refs: Vec<Value> = card
        .references
        .iter()
        .map(|r| json!({ "reference": r, "citation": r.citation(), "links": r.links() }))
        .collect();
    let mut out = json!({ "card": card, "references": refs, "areas": areas, "corpus": report });
    if let Some(note) = note {
        out["note"] = json!(note);
    }
    Ok(Json(out))
}

pub async fn reference(State(s): State<Shared>, Path(key): Path<String>) -> ApiResult<Value> {
    let r = s.kb.reference(&key).ok_or_else(|| ApiError::NotFound(format!("no reference `{key}`")))?;
    let facts = kurt_corpus::topics::facts_citing(&s.kb, &key);
    let paper = {
        let c = s.corpus.read().map_err(ApiError::internal)?;
        c.papers.iter().find(|p| p.kb_ref.as_deref() == Some(key.as_str())).map(super::corpus::shown)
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
/// kernel-checked certificates. What hypotheses change has no single answer:
/// it comes as a `scenario`.
pub async fn ask(State(s): State<Shared>, Json(b): Json<AskBody>) -> ApiResult<Value> {
    let kb = s.kb.clone();
    blocking(move || {
        let interp = nl::interpret(&kb, &b.question);
        let mut hyps = b.hypotheses.clone();
        for h in &interp.hypotheses {
            if !hyps.contains(h) {
                hyps.push(h.clone());
            }
        }
        let read = reason::parse_hypotheses(&hyps).map_err(ApiError::bad)?;
        let resp = match &interp.query {
            Some(query) => Some(reason::ask(&kb, query, &hyps, b.limit.unwrap_or(50)).map_err(ApiError::bad)?),
            None => None,
        };
        let scenario = match interp.intent {
            Intent::Worlds | Intent::WhatIf => {
                Some(verdict::scenario(&kb, &kb.model_with(&read).map_err(ApiError::bad)?))
            }
            _ => None,
        };
        // A question that is not one for the knowledge base may still be one
        // for the library.
        let unread = interp.intent == Intent::Unknown;
        let papers = if unread {
            let q = kurt_corpus::SearchQuery {
                q: b.question.clone(),
                question: true,
                limit: Some(8),
                ..Default::default()
            };
            let c = s.corpus.read().map_err(ApiError::internal)?;
            super::corpus::shown_hits(&c.search(Some(&kb), &q).hits, &s.downloads.all_in(&s.workspace))
        } else {
            Vec::new()
        };
        let named: Vec<Value> = interp
            .concepts
            .iter()
            .filter(|_| unread)
            .map(|id| json!({ "id": id, "name": kb.display(&Term::sym(id)) }))
            .collect();
        Ok(Json(json!({
            "interpretation": interp, "query": interp.query, "hypotheses": hyps, "assumed": assumed(&kb, &read),
            "response": resp, "scenario": scenario, "named": named, "papers": papers,
        })))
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
