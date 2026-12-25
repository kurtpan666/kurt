//! Papers as PDFs: analysed once per content and knowledge base, and
//! selections of text read on demand.

use axum::Json;
use axum::extract::State;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::Shared;
use crate::error::{ApiError, ApiResult, blocking};
use crate::layout::dep_layout;
use crate::workspace::sha256_hex;

#[derive(Debug, Deserialize)]
pub struct PdfBody {
    path: String,
}

/// Analyses a PDF of the workspace. The result is kept in Kurt's cache
/// under the hash of the file, and recomputed when the knowledge base
/// changes.
pub async fn analyze(State(s): State<Shared>, Json(b): Json<PdfBody>) -> ApiResult<Value> {
    let abs = s.workspace.resolve(&b.path)?;
    blocking(move || {
        let bytes = std::fs::read(&abs).map_err(|_| ApiError::NotFound(format!("no file `{}`", b.path)))?;
        let digest = sha256_hex(&bytes);
        let kb_digest = s.kb.theory().digest().to_string();
        let dir = s.workspace.cache_dir().join("pdf");
        let cache = dir.join(format!("{}-r{}.json", &digest[..32], kurt_paper::READER_VERSION));
        let cached = std::fs::read(&cache)
            .ok()
            .and_then(|t| serde_json::from_slice::<Value>(&t).ok())
            .filter(|v| v["analysis"]["kb_digest"].as_str() == Some(kb_digest.as_str()));
        let mut out = match cached {
            Some(v) => v,
            None => {
                let text = kurt_paper::extract(&bytes).map_err(ApiError::bad)?;
                let analysis = kurt_paper::analyze(&s.kb, &text, &digest[..16]);
                let layout = dep_layout(&analysis.graph);
                let v = json!({ "analysis": analysis, "layout": layout });
                if std::fs::create_dir_all(&dir).is_ok() {
                    let _ = std::fs::write(&cache, serde_json::to_vec(&v).unwrap_or_default());
                }
                v
            }
        };
        // The corpus record of the same paper, for what was reported about
        // it (broken, fixed, superseded): known from the download, or by
        // its title; and what was reported about the works it cites.
        let corpus = {
            let c = s.corpus.read().map_err(ApiError::internal)?;
            super::evidence::confront(&c, &mut out);
            let title = out["analysis"]["title"].as_str().unwrap_or("");
            s.downloads.id_of(&digest).and_then(|id| c.get(&id)).or_else(|| c.by_title(title)).map(super::corpus::shown)
        };
        out["path"] = json!(b.path);
        out["corpus"] = json!(corpus);
        Ok(Json(out))
    })
    .await
}

#[derive(Debug, Deserialize)]
pub struct SnippetBody {
    text: String,
}

/// Reads a passage selected in a paper: the concepts in it, the claim it
/// makes, and how that claim stands against the knowledge base.
pub async fn snippet(State(s): State<Shared>, Json(b): Json<SnippetBody>) -> ApiResult<Value> {
    if b.text.len() > 20_000 {
        return Err(ApiError::BadRequest("the selection is too long (20 000 characters at most)".into()));
    }
    let kb = s.kb.clone();
    blocking(move || {
        let analysis = kurt_paper::analyze_snippet(&kb, &b.text);
        let interpretation = kurt_kb::nl::interpret(&kb, &b.text);
        let names: Vec<Value> = {
            let mut seen = std::collections::BTreeSet::new();
            analysis
                .mentions
                .iter()
                .filter(|m| seen.insert(m.concept.clone()))
                .filter_map(|m| kb.concept(&m.concept))
                .map(|c| json!({ "id": c.id, "name": c.name, "kind": c.kind }))
                .collect()
        };
        Ok(Json(json!({ "analysis": analysis, "interpretation": interpretation, "concepts": names })))
    })
    .await
}
