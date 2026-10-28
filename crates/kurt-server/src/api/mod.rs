//! The JSON API.

pub mod corpus;
pub mod formal;
pub mod kb;
pub mod maps;
pub mod oracle;
pub mod papers;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::routing::{delete, get, post};
use serde_json::Value;

use crate::Shared;

/// What the interface shows about the optional language-model oracle.
pub fn oracle_status(s: &Shared) -> Value {
    s.oracle.as_ref().map(|o| o.describe()).unwrap_or(Value::Null)
}

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/status", get(kb::status))
        .route("/api/kb/concepts", get(kb::concepts))
        .route("/api/kb/concept/{id}", get(kb::concept))
        .route("/api/kb/ref/{key}", get(kb::reference))
        .route("/api/kb/profiles", get(kb::profiles))
        .route("/api/kb/lint", get(kb::lint))
        .route("/api/ask", post(kb::ask))
        .route("/api/oracle", post(oracle::propose))
        .route("/api/proof/graph", post(kb::proof_graph_handler))
        .route("/api/proof/check", post(kb::check_certificate))
        .route("/api/proof/export", post(kb::export_certificate))
        .route("/api/proof/run", post(kb::run_certificate))
        .route("/api/map/crypto", post(maps::crypto))
        .route("/api/map/complexity", post(maps::complexity))
        .route("/api/worlds", post(maps::worlds))
        .route("/api/papers", get(papers::list).post(papers::upload).layer(DefaultBodyLimit::max(128 << 20)))
        .route("/api/papers/fetch", post(papers::fetch))
        .route("/api/papers/example", post(papers::example))
        .route("/api/papers/{id}", get(papers::get).delete(papers::remove))
        .route("/api/papers/{id}/pdf", get(papers::pdf))
        .route("/api/snippet", post(papers::snippet))
        .route("/api/corpus/stats", get(corpus::stats))
        .route("/api/corpus/search", get(corpus::search))
        .route("/api/corpus/paper", get(corpus::paper))
        .route("/api/corpus/topic/{concept}", get(corpus::topic))
        .route("/api/corpus/sync", post(corpus::sync))
        .route("/api/corpus/import", post(corpus::import).layer(DefaultBodyLimit::max(64 << 20)))
        .route("/api/corpus/reset", delete(corpus::reset))
        .route("/api/games/examples", get(formal::game_examples))
        .route("/api/games/check", post(formal::check_games))
        .route("/api/protocols/examples", get(formal::protocol_examples))
        .route("/api/protocols/compile", post(formal::compile_protocol))
        .route("/api/tools", get(formal::tools))
        .route("/api/tools/template/{id}", get(formal::template))
        .route("/api/tools/run", post(formal::run))
}
