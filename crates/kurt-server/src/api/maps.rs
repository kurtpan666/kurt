//! The map of primitives, the inclusion diagram of complexity classes and
//! Impagliazzo's worlds, under hypotheses.

use axum::Json;
use axum::extract::State;
use kurt_kb::{maps, reason};
use kurt_viz::Direction;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::Shared;
use crate::error::{ApiError, ApiResult, blocking};
use crate::layout::graph_layout;

#[derive(Debug, Deserialize, Default)]
pub struct MapBody {
    #[serde(default)]
    hypotheses: Vec<String>,
    /// Restrict the complexity map to these classes.
    #[serde(default)]
    focus: Option<Vec<String>>,
    /// Restrict the crypto map to these node kinds.
    #[serde(default)]
    kinds: Option<Vec<String>>,
}

pub async fn crypto(State(s): State<Shared>, Json(b): Json<MapBody>) -> ApiResult<Value> {
    let kb = s.kb.clone();
    blocking(move || {
        let hyps = reason::parse_hypotheses(&b.hypotheses).map_err(ApiError::bad)?;
        let model = kb.model_with(&hyps).map_err(ApiError::bad)?;
        let mut g = maps::crypto_map(&kb, &model);
        if let Some(kinds) = &b.kinds {
            g.nodes.retain(|n| n.id.starts_with("joint:") || kinds.iter().any(|k| k == &n.kind));
            let keep: std::collections::HashSet<String> = g.nodes.iter().map(|n| n.id.clone()).collect();
            g.edges.retain(|e| keep.contains(&e.from) && keep.contains(&e.to));
            // Joint nodes that lost an input or the output are dropped too.
            let used: std::collections::HashSet<String> =
                g.edges.iter().flat_map(|e| [e.from.clone(), e.to.clone()]).collect();
            g.nodes.retain(|n| !n.id.starts_with("joint:") || used.contains(&n.id));
        }
        // Many sources (assumptions): bound the layer width so the map is
        // not a long strip.
        let width = (g.nodes.len() as f64).sqrt() * 200.0;
        let layout = graph_layout(&g, Direction::TopDown, Some(width.max(900.0)));
        let contradictions = reason::contradictions(&kb, &model);
        Ok(Json(json!({ "graph": g, "layout": layout, "contradictions": contradictions, "facts": model.len() })))
    })
    .await
}

pub async fn complexity(State(s): State<Shared>, Json(b): Json<MapBody>) -> ApiResult<Value> {
    let kb = s.kb.clone();
    blocking(move || {
        let hyps = reason::parse_hypotheses(&b.hypotheses).map_err(ApiError::bad)?;
        let model = kb.model_with(&hyps).map_err(ApiError::bad)?;
        let map = maps::complexity_map(&kb, &model, b.focus.as_deref());
        // Larger classes on top.
        let layout = graph_layout(&map.graph, Direction::BottomUp, None);
        let worlds = maps::worlds(&kb, &model);
        Ok(Json(json!({ "map": map, "layout": layout, "worlds": worlds })))
    })
    .await
}

pub async fn worlds(State(s): State<Shared>, Json(b): Json<MapBody>) -> ApiResult<Value> {
    let kb = s.kb.clone();
    blocking(move || {
        let hyps = reason::parse_hypotheses(&b.hypotheses).map_err(ApiError::bad)?;
        let model = kb.model_with(&hyps).map_err(ApiError::bad)?;
        Ok(Json(json!(maps::worlds(&kb, &model))))
    })
    .await
}
