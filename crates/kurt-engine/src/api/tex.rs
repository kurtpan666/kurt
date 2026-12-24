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
use kurt_tex::{BibItem, TexDoc, Wanted};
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
    /// The version of the keys that the client has already.
    #[serde(default)]
    keys: Option<String>,
}

/// A document read with the editor's unsaved text laid over one file.
pub(super) struct Opened {
    pub root: String,
    pub root_text: String,
    pub doc: TexDoc,
}

/// Reads the document that `path` belongs to, following `\input`.
pub(super) fn open(s: &Shared, path: &str, load: &kurt_tex::doc::Loader<'_>) -> Result<Opened, ApiError> {
    let text = load(path).ok_or_else(|| ApiError::NotFound(format!("no file `{path}`")))?;
    if text.len() > 8 << 20 {
        return Err(ApiError::BadRequest("the file is too large to analyse".into()));
    }
    let root = kurt_tex::find_root(path, &text, &|dir| s.workspace.tex_files_in(dir), load);
    let root_text = if root == path { text } else { load(&root).unwrap_or(text) };
    let shelf = |p: &str| s.shelf.get(&s.workspace.resolve(p).ok()?);
    let doc = kurt_tex::parse_with(&root, &root_text, load, &shelf);
    Ok(Opened { root, root_text, doc })
}

/// Reads the document `path` belongs to and analyses it.
pub async fn analyze(State(s): State<Shared>, Json(b): Json<AnalyzeBody>) -> ApiResult<Value> {
    let path = crate::workspace::clean(&b.path)?;
    blocking(move || {
        let start = Instant::now();
        let load = |p: &str| match &b.text {
            Some(t) if p == path => Some(t.clone()),
            _ => s.workspace.read_text(p),
        };
        let Opened { root, doc, .. } = open(&s, &path, &load)?;

        // The analysis depends on the sources, on the works they list and
        // on the knowledge base.
        let mut key_src = s.kb.theory().digest().to_string();
        for f in &doc.files {
            key_src.push('\0');
            key_src.push_str(f);
            key_src.push('\0');
            key_src.push_str(&load(f).unwrap_or_default());
        }
        for i in &doc.bibliography {
            key_src.push_str(&format!("\0{}\0{}\0{}\0{}", i.key, i.label, i.text, i.url));
        }
        key_src.push_str(&format!("\0{}", doc.missing.join(",")));
        let key = sha256_hex(key_src.as_bytes());
        // What the library says of the works cited is not part of the
        // analysis: papers are reported broken at any time. Nor are the keys
        // that could be cited, which are sent when they have changed.
        let files: Vec<_> = doc.bib_files.iter().filter_map(|f| join_path(dir_of(&root), f)).collect();
        let version = |f: &String| Some(version_of(&std::fs::metadata(s.workspace.resolve(f).ok()?).ok()?));
        let versions = files.iter().map(|f| format!("{f} {}", version(f).unwrap_or_default())).collect::<Vec<_>>();
        let versions = sha256_hex(versions.join("\0").as_bytes());
        let confront = |v: &mut Value| -> Result<(), ApiError> {
            super::evidence::confront(&*s.corpus.read().map_err(ApiError::internal)?, v);
            if b.keys.as_ref() != Some(&versions) {
                v["tex"]["keys"] = doc.bibs.iter().flat_map(|b| b.items()).map(|i| i.key.as_str()).collect();
            }
            v["tex"]["keys_version"] = json!(versions);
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
                "missing": doc.missing,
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
pub struct WorksBody {
    path: String,
    #[serde(default)]
    text: Option<String>,
    /// Words of the author, the title, the venue or the key.
    #[serde(default)]
    q: String,
    #[serde(default)]
    limit: Option<usize>,
}

/// The works that the document at `path` can cite already: entries of its
/// bibliography that fit `q`, the best first.
pub async fn works(State(s): State<Shared>, Json(b): Json<WorksBody>) -> ApiResult<Value> {
    let path = crate::workspace::clean(&b.path)?;
    blocking(move || {
        let load = |p: &str| match &b.text {
            Some(t) if p == path => Some(t.clone()),
            _ => s.workspace.read_text(p),
        };
        let doc = open(&s, &path, &load)?.doc;
        let wanted = Wanted::new(&b.q);
        let own = doc.written_out().filter_map(|i| Some((i, wanted.fit(&i.index())?)));
        let mut found: Vec<(&BibItem, u32)> = own.chain(doc.bibs.iter().flat_map(|b| b.find(wanted.clone()))).collect();
        // Of works that fit as well as each other, those cited come first,
        // then the later ones.
        let cited = |i: &BibItem| doc.cited.contains(&i.key);
        found.sort_by_cached_key(|(i, fit)| std::cmp::Reverse((*fit, cited(i), i.year.clone())));
        let total = found.len();
        found.truncate(b.limit.unwrap_or(20).min(200));
        // What the library has on them: a work may have been reported broken.
        let c = s.corpus.read().map_err(ApiError::internal)?;
        let texts: Vec<&str> = found.iter().map(|(i, _)| i.text.as_str()).collect();
        let entry = |((i, _), p): (&(&BibItem, u32), Option<&kurt_corpus::Paper>)| {
            let mut v = json!(i);
            v["cited"] = json!(cited(i));
            v["paper"] = json!(p.map(super::evidence::record));
            v
        };
        let works: Vec<Value> = found.iter().zip(c.cited(&texts)).map(entry).collect();
        Ok(Json(json!({ "works": works, "total": total })))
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
