//! The JSON API.

pub mod atlas;
pub mod cite;
pub mod claude;
pub mod corpus;
pub mod evidence;
pub mod formal;
pub mod fs;
pub mod kb;
pub mod oracle;
pub mod papers;
pub mod tex;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::routing::{delete, get, post, put};
use serde_json::Value;

use crate::Shared;

/// Who answers a question that Kurt cannot read, if the person allows it.
pub fn oracle_status(s: &Shared) -> Value {
    claude::answers(s).map(|o| o.describe()).unwrap_or(Value::Null)
}

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/status", get(kb::status))
        // The workspace.
        .route("/api/fs/list", get(fs::list))
        .route("/api/fs/read", get(fs::read))
        .route("/api/fs/stat", get(fs::stat))
        .route("/api/fs/write", put(fs::write).layer(DefaultBodyLimit::max(64 << 20)))
        .route("/api/fs/merge", post(fs::merge).layer(DefaultBodyLimit::max(128 << 20)))
        .route("/api/fs/create", post(fs::create))
        .route("/api/fs/rename", post(fs::rename))
        .route("/api/fs/delete", post(fs::delete))
        .route("/api/fs/upload", post(fs::upload).layer(DefaultBodyLimit::max(256 << 20)))
        .route("/api/fs/fetch", post(fs::fetch))
        .route("/api/fs/received", post(fs::received).layer(DefaultBodyLimit::max(256 << 20)))
        .route("/api/fs/example", post(fs::example))
        // LaTeX.
        .route("/api/tex/analyze", post(tex::analyze).layer(DefaultBodyLimit::max(16 << 20)))
        .route("/api/tex/works", post(tex::works).layer(DefaultBodyLimit::max(16 << 20)))
        .route("/api/tex/compile", post(tex::compile))
        .route("/api/tex/built", post(tex::built))
        .route("/api/tex/pdf", get(tex::pdf))
        .route("/api/tex/engines", get(tex::engines))
        .route("/api/tex/forward", post(tex::forward))
        .route("/api/tex/inverse", post(tex::inverse))
        // Papers.
        .route("/api/pdf/analyze", post(papers::analyze))
        .route("/api/snippet", post(papers::snippet))
        // The knowledge base.
        .route("/api/kb/lexicon", get(kb::lexicon))
        .route("/api/kb/concepts", get(kb::concepts))
        .route("/api/kb/concept/{id}", get(kb::concept))
        .route("/api/kb/ref/{key}", get(kb::reference))
        .route("/api/kb/profiles", get(kb::profiles))
        .route("/api/kb/lint", get(kb::lint))
        .route("/api/search", get(kb::search))
        .route("/api/ask", post(kb::ask))
        .route("/api/ask/evidence", post(evidence::evidence))
        .route("/api/ask/settle", post(evidence::settle))
        .route("/api/oracle", post(oracle::propose))
        // Claude, if the person wants it.
        .route("/api/claude", get(claude::access).put(claude::set_access))
        .route("/api/claude/check", post(claude::check))
        .route("/api/explain/plan", post(claude::plan))
        .route("/api/explain/start", post(claude::start))
        .route("/api/explain/state", get(claude::state))
        .route("/api/explain/stop", post(claude::stop))
        .route("/api/proof/graph", post(kb::proof_graph_handler))
        .route("/api/proof/check", post(kb::check_certificate))
        .route("/api/proof/export", post(kb::export_certificate))
        .route("/api/proof/run", post(kb::run_certificate))
        // The atlas.
        .route("/api/atlas", post(atlas::atlas))
        .route("/api/atlas/state", post(atlas::atlas_state))
        .route("/api/atlas/relation", post(atlas::relation))
        .route("/api/atlas/frontier", post(atlas::frontier))
        // Proofs and tools.
        .route("/api/games/check", post(formal::check_games))
        .route("/api/protocols/compile", post(formal::compile_protocol))
        .route("/api/tools", get(formal::tools))
        .route("/api/tools/template/{id}", get(formal::template))
        .route("/api/tools/run", post(formal::run))
        // The corpus.
        .route("/api/corpus/stats", get(corpus::stats))
        .route("/api/corpus/search", get(corpus::search))
        .route("/api/corpus/paper", get(corpus::paper))
        .route("/api/corpus/resolve", get(corpus::resolve))
        .route("/api/corpus/comments", get(corpus::comments))
        .route("/api/corpus/open", get(corpus::open_problems))
        .route("/api/corpus/cite", post(cite::cite).layer(DefaultBodyLimit::max(16 << 20)))
        .route("/api/corpus/topic/{concept}", get(corpus::topic))
        .route("/api/corpus/sync", post(corpus::sync))
        .route("/api/corpus/import", post(corpus::import).layer(DefaultBodyLimit::max(64 << 20)))
        .route("/api/corpus/reset", delete(corpus::reset))
}
