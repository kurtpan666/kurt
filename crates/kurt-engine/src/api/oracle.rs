//! Questions that Kurt cannot read: Claude proposes queries, Kurt checks
//! them.

use std::collections::BTreeSet;

use axum::Json;
use axum::extract::State;
use kurt_kb::reason;
use kurt_oracle::OracleError;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::Shared;
use crate::error::{ApiError, ApiResult, blocking};

#[derive(Debug, Deserialize)]
pub struct OracleBody {
    question: String,
}

/// Predicates and concept ids the proposals may use.
fn vocabulary(kb: &kurt_kb::KnowledgeBase) -> String {
    let mut preds: BTreeSet<String> = BTreeSet::new();
    for f in kb.theory().facts() {
        if let Some((p, n)) = f.atom.functor() {
            preds.insert(format!("{p}/{n}"));
        }
    }
    for r in kb.theory().rules() {
        if let Some((p, n)) = r.head.functor() {
            preds.insert(format!("{p}/{n}"));
        }
    }
    let concepts: Vec<String> =
        kb.concepts().iter().map(|c| format!("{} ({}, {})", c.id, c.name, c.kind.as_str())).collect();
    format!("Predicates: {}\n\nConcept ids: {}", preds.into_iter().collect::<Vec<_>>().join(", "), concepts.join("; "))
}

pub async fn propose(State(s): State<Shared>, Json(b): Json<OracleBody>) -> ApiResult<Value> {
    let Some(oracle) = super::claude::answers(&s) else {
        return Err(ApiError::Unavailable("Kurt is not to ask Claude about questions; see the settings".into()));
    };
    if b.question.trim().is_empty() || b.question.len() > 8000 {
        return Err(ApiError::BadRequest("ask a question of at most 8000 characters".into()));
    }
    let kb = s.kb.clone();
    let words = vocabulary(&kb);
    let proposals = oracle.propose(&b.question, &words).await.map_err(|e| match e {
        OracleError::Connection(_) | OracleError::Busy(_) => ApiError::Unavailable(e.to_string()),
        other => ApiError::bad(other),
    })?;
    blocking(move || {
        // Nothing that Claude says is reported as true: every proposal is
        // run, and only kernel-checked answers count.
        let checked: Vec<Value> = proposals
            .proposals
            .iter()
            .map(|p| match reason::ask(&kb, &p.query, &p.hypotheses, 20) {
                Ok(r) => {
                    let verified = r.answers.iter().all(|a| a.proofs.iter().all(|x| x.verified));
                    json!({ "proposal": p, "status": if r.answers.is_empty() { "not_derivable" } else if verified { "verified" } else { "unverified" }, "response": r })
                }
                Err(e) => json!({ "proposal": p, "status": "invalid", "error": e.to_string() }),
            })
            .collect();
        Ok(Json(json!({ "model": oracle.model(), "results": checked, "missing_concepts": proposals.missing_concepts })))
    })
    .await
}
