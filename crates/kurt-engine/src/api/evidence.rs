//! What a result rests on, confronted with the library: a proof is no better
//! than the papers it takes its lemmas from, and the library knows which of
//! those were reported broken, repaired or superseded.

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::State;
use kurt_corpus::{Corpus, Paper, Standing};
use kurt_kb::{reason, verdict};
use kurt_kernel::Term;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::Shared;
use crate::error::{ApiError, ApiResult, blocking};

/// What the library has on a work.
pub(super) fn record(p: &Paper) -> Value {
    let p = super::corpus::shown(p);
    json!({ "id": p.id, "title": p.title, "standing": p.standing, "reported": p.reported() })
}

#[derive(Debug, Deserialize)]
pub struct EvidenceBody {
    /// The atom that was asked for, as a proof's `goal`.
    goal: String,
    #[serde(default)]
    hypotheses: Vec<String>,
}

impl EvidenceBody {
    fn read(&self) -> Result<(Term, Vec<Term>), ApiError> {
        let goal = Term::parse(&self.goal).map_err(ApiError::bad)?;
        if !goal.is_ground() {
            return Err(ApiError::BadRequest("name one answer: the goal has variables".into()));
        }
        Ok((goal, reason::parse_hypotheses(&self.hypotheses).map_err(ApiError::bad)?))
    }
}

/// Which publications and hypotheses an answer cannot do without, and what
/// was reported about those publications.
pub async fn evidence(State(s): State<Shared>, Json(b): Json<EvidenceBody>) -> ApiResult<Value> {
    blocking(move || {
        let (goal, hyps) = b.read()?;
        let e = kurt_kb::evidence::evidence(&s.kb, &goal, &hyps)
            .map_err(ApiError::bad)?
            .ok_or_else(|| ApiError::NotFound("the knowledge base does not derive this".into()))?;
        let c = s.corpus.read().map_err(ApiError::internal)?;
        let works: BTreeMap<&str, Value> = c
            .papers
            .iter()
            .filter_map(|p| Some((p.kb_ref.as_deref()?, p)))
            .filter(|(key, _)| e.results.iter().any(|r| r.key == *key))
            .map(|(key, p)| (key, record(p)))
            .collect();
        Ok(Json(json!({ "evidence": e, "works": works })))
    })
    .await
}

/// Which further assumptions would decide a question that is open. Each takes
/// a model of its own, so this is asked apart from the answer.
pub async fn settle(State(s): State<Shared>, Json(b): Json<EvidenceBody>) -> ApiResult<Value> {
    blocking(move || {
        let (goal, hyps) = b.read()?;
        let settles = verdict::settles(&s.kb, &goal, &hyps).map_err(ApiError::bad)?;
        Ok(Json(json!({ "settles": settles })))
    })
    .await
}

/// Adds to the analysis of a paper what the library knows about the works it
/// cites: `cited` maps keys of the bibliography to papers, and a statement
/// whose proof takes something from a work that was reported broken, repaired
/// or superseded gets a note that says so.
pub fn confront(c: &Corpus, out: &mut Value) {
    let entries: Vec<(String, String)> = out["analysis"]["bibliography"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|b| Some((b["key"].as_str()?.to_string(), b["text"].as_str()?.to_string())))
        .collect();
    let texts: Vec<&str> = entries.iter().map(|e| e.1.as_str()).collect();
    let mut cited = serde_json::Map::new();
    let mut reported: Vec<(&str, &Paper, Standing)> = Vec::new();
    for ((key, _), p) in entries.iter().zip(c.cited(&texts)) {
        let Some(p) = p else { continue };
        cited.insert(key.clone(), record(p));
        reported.extend(p.standing.map(|st| (key.as_str(), p, st)));
    }
    let reading = &mut out["analysis"]["reading"];
    for (key, p, standing) in reported {
        let (weight, advice) = match standing {
            Standing::Broken => ("gap", ""),
            Standing::Repaired => ("look", " Check which version is used."),
            Standing::Superseded => ("info", ""),
        };
        let text = format!(
            "Takes something from [{key}], reported {}.{advice}",
            super::corpus::shown(p).reported().join("; ")
        );
        let note =
            |id: &str| json!({ "element": id, "kind": "reported", "weight": weight, "text": text, "paper": p.id });
        // The statement whose own proof uses it goes on the list of the
        // paper; those that build on that statement carry the note too.
        let own: Vec<String> = reading["imports"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|i| i["key"] == key)
            .flat_map(|i| i["used_in"].as_array().into_iter().flatten())
            .filter_map(|id| id.as_str().map(str::to_string))
            .collect();
        if let Some(all) = reading["statements"].as_object_mut() {
            for (id, x) in all.iter_mut() {
                let uses = x["imports"].as_array().is_some_and(|i| i.iter().any(|k| k == key));
                if let (true, Some(notes)) = (uses, x["notes"].as_array_mut()) {
                    notes.insert(0, note(id));
                }
            }
        }
        if let Some(notes) = reading["notes"].as_array_mut() {
            for id in own {
                let at = if weight == "gap" { 0 } else { notes.len() };
                notes.insert(at, note(&id));
            }
        }
    }
    out["cited"] = Value::Object(cited);
}
