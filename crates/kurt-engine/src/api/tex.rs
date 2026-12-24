//! LaTeX documents: structure and analysis as you type, compilation, and
//! SyncTeX between the source and the PDF.

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Json;
use axum::body::Body;
use axum::extract::{Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use kurt_tex::doc::{dir_of, join_path};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::Shared;
use crate::error::{ApiError, ApiResult, blocking};
use crate::layout::dep_layout;
use crate::workspace::{sha256_hex, version_of};

#[derive(Debug, Deserialize)]
pub struct AnalyzeBody {
    path: String,
    /// The editor's buffer, when it differs from the file on disk.
    #[serde(default)]
    text: Option<String>,
}

/// Reads the document `path` belongs to (following `\input`, with the
/// editor's unsaved text laid over the file) and analyses it.
pub async fn analyze(State(s): State<Shared>, Json(b): Json<AnalyzeBody>) -> ApiResult<Value> {
    let path = crate::workspace::clean(&b.path)?;
    blocking(move || {
        let start = Instant::now();
        let overlay = b.text;
        let load = |p: &str| -> Option<String> {
            if p == path
                && let Some(t) = &overlay
            {
                return Some(t.clone());
            }
            s.workspace.read_text(p)
        };
        let text = load(&path).ok_or_else(|| ApiError::NotFound(format!("no file `{path}`")))?;
        if text.len() > 8 << 20 {
            return Err(ApiError::BadRequest("the file is too large to analyse".into()));
        }
        let root = kurt_tex::find_root(&path, &text, &|dir| s.workspace.tex_files_in(dir), &load);
        let root_text = if root == path { text } else { load(&root).unwrap_or(text) };
        let doc = kurt_tex::parse(&root, &root_text, &load);

        // The analysis depends on the sources and on the knowledge base.
        let mut key_src = s.kb.theory().digest().to_string();
        for f in &doc.files {
            key_src.push('\0');
            key_src.push_str(f);
            key_src.push('\0');
            key_src.push_str(&load(f).unwrap_or_default());
        }
        let key = sha256_hex(key_src.as_bytes());
        // What the library says of the works cited is not part of the
        // analysis: papers are reported broken at any time.
        let confront = |v: &mut Value| -> Result<(), ApiError> {
            super::evidence::confront(&*s.corpus.read().map_err(ApiError::internal)?, v);
            Ok(())
        };
        if let Some(hit) = s.memo.get(&key) {
            let mut v = (*hit).clone();
            v["path"] = json!(path);
            v["cached"] = json!(true);
            confront(&mut v)?;
            return Ok(Json(v));
        }

        let analysis = kurt_paper::analyze_tex(&s.kb, &doc, &key[..16]);
        let layout = dep_layout(&analysis.graph);
        let mut out = json!({
            "path": path,
            "root": root,
            "analysis": analysis,
            "layout": layout,
            "tex": {
                "files": doc.files,
                "class": doc.class,
                "packages": doc.packages,
                "labels": doc.labels,
                "diagnostics": doc.diagnostics,
                "bibliography": doc.bibliography,
                "bib_files": doc.bib_files,
                "cited": doc.cited,
                "has_document": doc.has_document,
                "words": doc.words,
            },
            "elapsed_ms": start.elapsed().as_secs_f64() * 1000.0,
        });
        s.memo.put(key, Arc::new(out.clone()));
        confront(&mut out)?;
        Ok(Json(out))
    })
    .await
}

#[derive(Debug, Deserialize)]
pub struct CompileBody {
    path: String,
}

fn root_of(s: &Shared, path: &str) -> Result<String, ApiError> {
    let load = |p: &str| s.workspace.read_text(p);
    let text = load(path).ok_or_else(|| ApiError::NotFound(format!("no file `{path}`")))?;
    Ok(kurt_tex::find_root(path, &text, &|dir| s.workspace.tex_files_in(dir), &load))
}

fn pdf_path(s: &Shared, root: &str) -> std::path::PathBuf {
    let stem = root.rsplit('/').next().unwrap_or(root).trim_end_matches(".tex");
    s.workspace.build_dir(root).join(format!("{stem}.pdf"))
}

/// Compiles the document `path` belongs to. The build goes to Kurt's data
/// directory, so the workspace stays free of auxiliary files.
pub async fn compile(State(s): State<Shared>, Json(b): Json<CompileBody>) -> ApiResult<Value> {
    let path = crate::workspace::clean(&b.path)?;
    blocking(move || {
        let root = root_of(&s, &path)?;
        let abs = s.workspace.resolve(&root)?;
        let out = s.workspace.build_dir(&root);
        let result = kurt_tex::engine::compile(&abs, &out, Duration::from_secs(240)).map_err(|e| match e {
            kurt_tex::CompileError::NoEngine => ApiError::Unavailable(e.to_string()),
            other => ApiError::internal(other),
        })?;
        // Files are named relative to the directory TeX ran in.
        let dir = dir_of(&root).to_string();
        let mut v = serde_json::to_value(&result).map_err(ApiError::internal)?;
        if let Some(items) = v["log"]["items"].as_array_mut() {
            for item in items {
                if let Some(f) = item["file"].as_str() {
                    let rel = if f.starts_with('/') {
                        s.workspace.relative(std::path::Path::new(f))
                    } else {
                        join_path(&dir, f)
                    };
                    item["file"] = json!(rel);
                }
            }
        }
        let version = std::fs::metadata(pdf_path(&s, &root)).ok().map(|m| version_of(&m));
        v["root"] = json!(root);
        v["pdf_version"] = json!(version);
        Ok(Json(v))
    })
    .await
}

#[derive(Debug, Deserialize)]
pub struct RootQuery {
    root: String,
}

/// The PDF of the last build, if any.
pub async fn pdf(State(s): State<Shared>, Query(q): Query<RootQuery>) -> Result<Response, ApiError> {
    let root = crate::workspace::clean(&q.root)?;
    let path = pdf_path(&s, &root);
    let bytes =
        tokio::fs::read(&path).await.map_err(|_| ApiError::NotFound("this document has not been built".into()))?;
    Ok((
        StatusCode::OK,
        [(header::CONTENT_TYPE, "application/pdf"), (header::CACHE_CONTROL, "no-store")],
        Body::from(bytes),
    )
        .into_response())
}

/// Whether a build exists, without compiling.
pub async fn built(State(s): State<Shared>, Json(b): Json<CompileBody>) -> ApiResult<Value> {
    let path = crate::workspace::clean(&b.path)?;
    blocking(move || {
        let root = root_of(&s, &path)?;
        let version = std::fs::metadata(pdf_path(&s, &root)).ok().map(|m| version_of(&m));
        Ok(Json(json!({ "root": root, "pdf_version": version, "engines": engines_json(&s) })))
    })
    .await
}

fn engines_json(s: &Shared) -> Value {
    let engines = s.engines.get_or_init(kurt_tex::engine::detect);
    json!({
        "engines": engines.iter().map(|e| e.id).collect::<Vec<_>>(),
        "synctex": kurt_tex::synctex::available(),
    })
}

pub async fn engines(State(s): State<Shared>) -> ApiResult<Value> {
    blocking(move || Ok(Json(engines_json(&s)))).await
}

#[derive(Debug, Deserialize)]
pub struct ForwardBody {
    root: String,
    file: String,
    line: u32,
    #[serde(default)]
    column: u32,
}

/// From a source line to the places it produced in the PDF.
pub async fn forward(State(s): State<Shared>, Json(b): Json<ForwardBody>) -> ApiResult<Value> {
    let root = crate::workspace::clean(&b.root)?;
    let file = s.workspace.resolve(&b.file)?;
    blocking(move || {
        let spots = kurt_tex::synctex::forward(&pdf_path(&s, &root), &file, b.line, b.column);
        Ok(Json(json!({ "spots": spots })))
    })
    .await
}

#[derive(Debug, Deserialize)]
pub struct InverseBody {
    root: String,
    page: u32,
    x: f64,
    y: f64,
}

/// From a point of the PDF to the source line behind it.
pub async fn inverse(State(s): State<Shared>, Json(b): Json<InverseBody>) -> ApiResult<Value> {
    let root = crate::workspace::clean(&b.root)?;
    blocking(move || {
        let spot = kurt_tex::synctex::inverse(&pdf_path(&s, &root), b.page, b.x, b.y);
        let out = spot.and_then(|sp| {
            let rel = s.workspace.relative(std::path::Path::new(&sp.file))?;
            Some(json!({ "file": rel, "line": sp.line, "column": sp.column }))
        });
        Ok(Json(json!({ "spot": out })))
    })
    .await
}
