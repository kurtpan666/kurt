//! The web interface: embedded in the binary, or served from a directory
//! during development (`--web-dir web`).

use std::path::{Component, Path, PathBuf};

use axum::body::Body;
use axum::http::{StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "../../web/dist/"]
struct Embedded;

fn content_type(path: &str) -> String {
    let ct = mime_guess::from_path(path).first_or_octet_stream().essence_str().to_string();
    if ct.starts_with("text/") || ct == "application/javascript" || ct == "image/svg+xml" {
        format!("{ct}; charset=utf-8")
    } else {
        ct
    }
}

fn respond(path: &str, bytes: Vec<u8>) -> Response {
    // Bundles carry a content hash in their name and never change; the rest
    // is revalidated.
    let hashed = path.starts_with("assets/") || path.starts_with("pdfjs/");
    let cache = if hashed { "public, max-age=31536000, immutable" } else { "no-cache" };
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, content_type(path))
        .header(header::CACHE_CONTROL, cache)
        .header("x-content-type-options", "nosniff")
        .body(Body::from(bytes))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

fn safe_join(dir: &Path, rel: &str) -> Option<PathBuf> {
    let p = Path::new(rel);
    if p.components().any(|c| !matches!(c, Component::Normal(_))) {
        return None;
    }
    Some(dir.join(p))
}

fn load(web_dir: Option<&Path>, path: &str) -> Option<Vec<u8>> {
    match web_dir {
        Some(dir) => safe_join(dir, path).and_then(|p| std::fs::read(p).ok()),
        None => Embedded::get(path).map(|f| f.data.into_owned()),
    }
}

/// Serves a file of the interface, falling back to `index.html` for the
/// application's own routes.
pub fn serve(web_dir: Option<&Path>, uri: &Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    if let Some(bytes) = load(web_dir, path) {
        return respond(path, bytes);
    }
    let last = path.rsplit('/').next().unwrap_or(path);
    if !last.contains('.')
        && let Some(bytes) = load(web_dir, "index.html")
    {
        return respond("index.html", bytes);
    }
    (StatusCode::NOT_FOUND, "not found").into_response()
}
