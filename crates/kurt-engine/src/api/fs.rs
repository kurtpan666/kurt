//! The files of the workspace.

use std::path::Path;

use axum::Json;
use axum::body::{Body, Bytes};
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use kurt_corpus::Paper;
use kurt_tex::encoding::{Encoding, decode};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::Shared;
use crate::downloads::Download;
use crate::error::{ApiError, ApiResult, blocking};
use crate::merge::{self, Side};
use crate::workspace::{self, EXAMPLE, version_of};

#[derive(Debug, Deserialize)]
pub struct PathQuery {
    path: String,
    /// The version the client last saw; a write is refused when the file
    /// has changed since.
    #[serde(default)]
    base: Option<String>,
    /// How the file is encoded that the text in the body is for.
    #[serde(default)]
    encoding: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ReadQuery {
    path: String,
    /// The file is a text: send it as UTF-8, and say how it is encoded.
    #[serde(default)]
    text: bool,
}

pub async fn list(State(s): State<Shared>) -> ApiResult<Value> {
    blocking(move || {
        let (entries, truncated) = s.workspace.list();
        Ok(Json(json!({
            "root": s.workspace.root().display().to_string(),
            "name": s.workspace.name(),
            "entries": entries,
            "truncated": truncated,
        })))
    })
    .await
}

fn content_type(path: &str) -> String {
    let ct = mime_guess::from_path(path).first_or_octet_stream();
    let text = matches!(
        path.rsplit('.').next().unwrap_or(""),
        "tex"
            | "bib"
            | "sty"
            | "cls"
            | "hop"
            | "anb"
            | "kl"
            | "v"
            | "lean"
            | "thy"
            | "ec"
            | "pv"
            | "spthy"
            | "vp"
            | "smt2"
            | "fst"
            | "ocv"
            | "cv"
            | "sp"
            | "md"
            | "txt"
            | "toml"
            | "json"
            | "yaml"
            | "yml"
            | "bst"
            | "tikz"
    );
    if text || ct.type_() == "text" { "text/plain; charset=utf-8".to_string() } else { ct.essence_str().to_string() }
}

pub async fn read(State(s): State<Shared>, Query(q): Query<ReadQuery>) -> Result<Response, ApiError> {
    let abs = s.workspace.resolve(&q.path)?;
    let meta = tokio::fs::metadata(&abs).await.map_err(|_| ApiError::NotFound(format!("no file `{}`", q.path)))?;
    if meta.is_dir() {
        return Err(ApiError::BadRequest(format!("`{}` is a directory", q.path)));
    }
    if meta.len() > 256 << 20 {
        return Err(ApiError::BadRequest("the file is larger than 256 MB".into()));
    }
    let bytes = tokio::fs::read(&abs).await.map_err(ApiError::internal)?;
    let (bytes, encoding) = match q.text.then(|| decode(&bytes)) {
        Some((text, e)) => (text.into_bytes(), e.name()),
        None => (bytes, "bytes"),
    };
    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, content_type(&q.path)),
            (header::CACHE_CONTROL, "no-store".to_string()),
            (header::HeaderName::from_static("x-kurt-version"), version_of(&meta)),
            (header::HeaderName::from_static("x-kurt-encoding"), encoding.to_string()),
            (header::HeaderName::from_static("x-content-type-options"), "nosniff".to_string()),
        ],
        Body::from(bytes),
    )
        .into_response())
}

pub async fn stat(State(s): State<Shared>, Query(q): Query<PathQuery>) -> ApiResult<Value> {
    let abs = s.workspace.resolve(&q.path)?;
    match tokio::fs::metadata(&abs).await {
        Ok(meta) => {
            Ok(Json(json!({ "exists": true, "dir": meta.is_dir(), "size": meta.len(), "version": version_of(&meta) })))
        }
        Err(_) => Ok(Json(json!({ "exists": false }))),
    }
}

/// How a client says a file is encoded.
fn encoding(name: &str) -> Result<Encoding, ApiError> {
    Encoding::from_name(name).ok_or_else(|| ApiError::BadRequest(format!("no encoding `{name}`")))
}

fn cannot_write(rel: &str, e: &std::io::Error) -> ApiError {
    let why = match e.kind() {
        std::io::ErrorKind::PermissionDenied => "it is protected".to_string(),
        std::io::ErrorKind::StorageFull => "the disk is full".to_string(),
        _ => e.to_string(),
    };
    ApiError::Internal(format!("{} was not saved: {why}", rel.rsplit('/').next().unwrap_or(rel)))
}

/// `PUT /api/fs/write?path=...&base=...` with the content as the body. A
/// text comes with the `encoding` that the file was read in. When that one
/// `lacked` a character, the file is UTF-8 from then on.
pub async fn write(State(s): State<Shared>, Query(q): Query<PathQuery>, body: Bytes) -> Result<Response, ApiError> {
    let abs = s.workspace.resolve(&q.path)?;
    if abs == s.workspace.root() {
        return Err(ApiError::BadRequest("give a file path".into()));
    }
    blocking(move || {
        let turn = workspace::turn();
        if let (Some(base), Ok(meta)) = (&q.base, std::fs::metadata(&abs)) {
            let current = version_of(&meta);
            if &current != base {
                return Ok((
                    StatusCode::CONFLICT,
                    Json(json!({ "error": "the file changed on disk", "version": current })),
                )
                    .into_response());
            }
        }
        let Some(name) = &q.encoding else {
            let version = turn.write(&abs, &body).map_err(|e| cannot_write(&q.path, &e))?;
            return Ok(Json(json!({ "version": version })).into_response());
        };
        let text = std::str::from_utf8(&body).map_err(ApiError::bad)?;
        let written = turn.write_text(&abs, text, encoding(name)?);
        Ok(Json(written.map_err(|e| cannot_write(&q.path, &e))?).into_response())
    })
    .await
}

#[derive(Debug, Deserialize)]
pub struct MergeBody {
    path: String,
    /// The text as it is in the editor,
    text: String,
    /// and as it was in the file when the two were last the same.
    was: String,
    encoding: String,
    /// What to do when both changed the same lines: by default, nothing.
    #[serde(default)]
    clash: Option<Clash>,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Clash {
    /// What is in the editor counts,
    Mine,
    /// or what is in the file.
    Theirs,
    /// The text of the editor goes into a file of its own.
    Aside,
}

/// Brings a text that is being edited and its file together when another
/// program changed the file. The answer has what is to change in the editor.
pub async fn merge(State(s): State<Shared>, Json(b): Json<MergeBody>) -> Result<Response, ApiError> {
    let abs = s.workspace.resolve(&b.path)?;
    blocking(move || {
        let turn = workspace::turn();
        let gone = |_| ApiError::NotFound(format!("no file `{}`", b.path));
        let version = version_of(&std::fs::metadata(&abs).map_err(gone)?);
        let (theirs, found) = decode(&std::fs::read(&abs).map_err(gone)?);
        let side = match b.clash {
            Some(Clash::Mine) => Some(Side::Mine),
            Some(Clash::Theirs) => Some(Side::Theirs),
            Some(Clash::Aside) | None => None,
        };
        let mut aside = None;
        let now = match merge::merge(&b.was, &b.text, &theirs, side) {
            Some(both) => both,
            None if b.clash.is_some() => {
                let (dir, name) = b.path.rsplit_once('/').unwrap_or(("", &b.path));
                let rel = s.workspace.free_name(dir, name)?;
                let written = turn.write_text(&s.workspace.resolve(&rel)?, &b.text, encoding(&b.encoding)?);
                written.map_err(|e| cannot_write(&rel, &e))?;
                aside = Some(rel);
                theirs.clone()
            }
            None => {
                let e = json!({ "error": "the same lines were changed elsewhere", "version": version });
                return Ok((StatusCode::CONFLICT, Json(e)).into_response());
            }
        };
        let mut answer = if now == theirs {
            json!({ "version": version, "encoding": found.name() })
        } else {
            json!(turn.write_text(&abs, &now, found).map_err(|e| cannot_write(&b.path, &e))?)
        };
        answer["edits"] = json!(merge::edits(&b.text, &now));
        answer["aside"] = json!(aside);
        Ok(Json(answer).into_response())
    })
    .await
}

#[derive(Debug, Deserialize)]
pub struct CreateBody {
    path: String,
    #[serde(default)]
    dir: bool,
    /// A template name (`paper`, `hop`, `anb`); by default the extension.
    #[serde(default)]
    template: Option<String>,
    #[serde(default)]
    content: Option<String>,
}

pub async fn create(State(s): State<Shared>, Json(b): Json<CreateBody>) -> ApiResult<Value> {
    let rel = workspace::clean(&b.path)?;
    if rel.is_empty() {
        return Err(ApiError::BadRequest("give a name".into()));
    }
    let abs = s.workspace.resolve(&rel)?;
    blocking(move || {
        if abs.exists() {
            return Err(ApiError::BadRequest(format!("`{rel}` already exists")));
        }
        if b.dir {
            std::fs::create_dir_all(&abs).map_err(ApiError::internal)?;
            return Ok(Json(json!({ "path": rel, "dir": true })));
        }
        if let Some(parent) = abs.parent() {
            std::fs::create_dir_all(parent).map_err(ApiError::internal)?;
        }
        let name = rel.rsplit('/').next().unwrap_or(&rel);
        let (stem, ext) = name.rsplit_once('.').unwrap_or((name, ""));
        let title = stem.replace(['_', '-'], " ");
        let content =
            b.content.or_else(|| workspace::template(b.template.as_deref().unwrap_or(ext), &title)).unwrap_or_default();
        std::fs::write(&abs, content).map_err(ApiError::internal)?;
        Ok(Json(json!({ "path": rel, "dir": false })))
    })
    .await
}

fn file_name_of(abs: &Path) -> String {
    abs.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

#[derive(Debug, Deserialize)]
pub struct RenameBody {
    from: String,
    to: String,
}

pub async fn rename(State(s): State<Shared>, Json(b): Json<RenameBody>) -> ApiResult<Value> {
    let from_rel = workspace::clean(&b.from)?;
    let to_rel = workspace::clean(&b.to)?;
    if from_rel.is_empty() || to_rel.is_empty() {
        return Err(ApiError::BadRequest("give both names".into()));
    }
    let from = s.workspace.resolve(&from_rel)?;
    let to = s.workspace.resolve(&to_rel)?;
    blocking(move || {
        if !from.exists() {
            return Err(ApiError::NotFound(format!("no `{from_rel}`")));
        }
        // On most Macs `Paper.tex` is also found as `paper.tex`.
        let respelled = from_rel != to_rel
            && from_rel.to_lowercase() == to_rel.to_lowercase()
            && from.canonicalize().ok() == to.canonicalize().ok();
        if to.exists() && !respelled {
            return Err(ApiError::BadRequest(format!("`{to_rel}` already exists")));
        }
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).map_err(ApiError::internal)?;
        }
        std::fs::rename(&from, &to).map_err(ApiError::internal)?;
        // What a PDF says is formalized where goes with it.
        let links = |abs: &Path| abs.with_file_name(format!("{}.links.json", file_name_of(abs)));
        if from_rel.to_lowercase().ends_with(".pdf") && links(&from).is_file() && !links(&to).exists() {
            std::fs::rename(links(&from), links(&to)).map_err(ApiError::internal)?;
        }
        Ok(Json(json!({ "path": to_rel })))
    })
    .await
}

#[derive(Debug, Deserialize)]
pub struct DeleteBody {
    path: String,
}

/// Moves a file to Kurt's trash.
pub async fn delete(State(s): State<Shared>, Json(b): Json<DeleteBody>) -> ApiResult<Value> {
    blocking(move || {
        let to = s.workspace.trash(&b.path)?;
        Ok(Json(json!({ "trashed": b.path, "kept_at": to.display().to_string() })))
    })
    .await
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let Some(Ok(v)) = s.get(i + 1..i + 3).map(|x| u8::from_str_radix(x, 16))
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[derive(Debug, Deserialize)]
pub struct UploadQuery {
    #[serde(default)]
    dir: String,
}

/// `POST /api/fs/upload?dir=...` with the file as the body and its
/// (percent-encoded) name in `X-Filename`. An existing file is never
/// replaced: the upload gets a free name.
pub async fn upload(
    State(s): State<Shared>,
    Query(q): Query<UploadQuery>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Value> {
    if body.is_empty() {
        return Err(ApiError::BadRequest("empty upload".into()));
    }
    let name =
        headers.get("x-filename").and_then(|v| v.to_str().ok()).map(percent_decode).unwrap_or_else(|| "upload".into());
    blocking(move || {
        // The same bytes already in the folder: open that file instead.
        let digest = workspace::sha256_hex(&body);
        let dir_abs = s.workspace.resolve(&q.dir)?;
        if let Ok(rd) = std::fs::read_dir(&dir_abs) {
            for e in rd.filter_map(Result::ok) {
                let same_size = e.metadata().map(|m| m.is_file() && m.len() == body.len() as u64).unwrap_or(false);
                if same_size
                    && let Ok(existing) = std::fs::read(e.path())
                    && workspace::sha256_hex(&existing) == digest
                    && let Some(rel) = s.workspace.relative(&e.path())
                {
                    return Ok(Json(json!({ "path": rel, "existing": true })));
                }
            }
        }
        let rel = s.workspace.free_name(&q.dir, &name)?;
        let abs = s.workspace.resolve(&rel)?;
        if let Some(parent) = abs.parent() {
            std::fs::create_dir_all(parent).map_err(ApiError::internal)?;
        }
        std::fs::write(&abs, &body).map_err(ApiError::internal)?;
        Ok(Json(json!({ "path": rel, "existing": false })))
    })
    .await
}

#[derive(Debug, Deserialize)]
pub struct FetchBody {
    #[serde(default)]
    url: Option<String>,
    /// A corpus paper; its PDF link is used.
    #[serde(default)]
    corpus_id: Option<String>,
}

/// Recognises `eprint 2016/260`, `arXiv:2301.00001` and bare identifiers.
pub fn paper_url(input: &str) -> Option<String> {
    let t = input.trim();
    if t.starts_with("https://") || t.starts_with("http://") {
        // Landing pages to PDFs.
        if let Some(rest) = t.strip_prefix("https://eprint.iacr.org/")
            && rest.split('/').count() == 2
            && rest.chars().all(|c| c.is_ascii_digit() || c == '/')
        {
            return Some(format!("https://eprint.iacr.org/{rest}.pdf"));
        }
        if let Some(rest) = t.strip_prefix("https://arxiv.org/abs/") {
            return Some(format!("https://arxiv.org/pdf/{rest}"));
        }
        return Some(t.to_string());
    }
    let lower = t.to_ascii_lowercase();
    let id = lower.strip_prefix("eprint").or_else(|| lower.strip_prefix("iacr")).map(|r| r.trim_matches([' ', ':']));
    if let Some(id) = id
        && let Some((y, n)) = id.split_once('/')
        && y.len() == 4
        && y.chars().all(|c| c.is_ascii_digit())
        && !n.is_empty()
        && n.chars().all(|c| c.is_ascii_digit())
    {
        return Some(format!("https://eprint.iacr.org/{y}/{n}.pdf"));
    }
    let id = lower.strip_prefix("arxiv").map(|r| r.trim_matches([' ', ':'])).unwrap_or(&lower);
    let arxiv = id.len() >= 9
        && id.split_once('.').is_some_and(|(a, b)| {
            a.len() == 4
                && a.chars().all(|c| c.is_ascii_digit())
                && (4..=7).contains(&b.len())
                && b.chars().all(|c| c.is_ascii_digit() || c == 'v')
        });
    arxiv.then(|| format!("https://arxiv.org/pdf/{id}"))
}

/// What a file can be called after a title: its words, up to a length.
fn plain(title: &str) -> String {
    let kept: String =
        title.chars().map(|c| if c.is_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { ' ' }).collect();
    let mut name = String::new();
    for word in kept.split_whitespace() {
        if !name.is_empty() && name.chars().count() + word.chars().count() >= 64 {
            break;
        }
        name.push_str(if name.is_empty() { "" } else { " " });
        name.extend(word.chars().take(64));
    }
    name.trim_matches(['.', ' ']).to_string()
}

/// A name for the PDF of a paper that is known by its address only.
fn file_name(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or(url).trim_end_matches('/');
    let tail = percent_decode(path.rsplit('/').next().unwrap_or_default());
    let stem = plain(tail.strip_suffix(".pdf").unwrap_or(&tail));
    let before = path.strip_prefix("https://eprint.iacr.org/").and_then(|r| r.split_once('/'));
    match before {
        Some((year, _)) => format!("ePrint {year}-{stem}.pdf"),
        None if path.starts_with("https://arxiv.org/") => format!("arXiv {stem}.pdf"),
        None if stem.is_empty() => "paper.pdf".into(),
        None => format!("{stem}.pdf"),
    }
}

/// The title at the top of a PDF.
fn typeset_title(pdf: &[u8]) -> Option<String> {
    let heading = kurt_paper::extract(pdf).ok()?.meta.heading?;
    (2..40).contains(&heading.split_whitespace().count()).then_some(heading)
}

/// Puts the PDF of a paper into `papers/`, and notes which paper it is.
fn keep(s: &Shared, known: Option<&Paper>, url: &str, bytes: &[u8]) -> Result<Value, ApiError> {
    let title = known.map(|p| kurt_tex::readable(&p.title)).or_else(|| typeset_title(bytes));
    let name = title.map(|t| plain(&t)).filter(|n| !n.is_empty());
    let name = name.map_or_else(|| file_name(url), |n| format!("{n}.pdf"));
    let rel = s.workspace.free_name("papers", &name)?;
    let abs = s.workspace.resolve(&rel)?;
    if let Some(parent) = abs.parent() {
        std::fs::create_dir_all(parent).map_err(ApiError::internal)?;
    }
    std::fs::write(&abs, bytes).map_err(ApiError::internal)?;
    let id = known.map(|p| p.id.clone());
    if let Some(id) = &id {
        let digest = workspace::sha256_hex(bytes);
        let d = Download { id: id.clone(), digest, size: bytes.len() as u64, file: abs };
        // Without this note, the paper is recognised by its title.
        if let Err(e) = s.downloads.record(d) {
            tracing::warn!("the download was not recorded: {e}");
        }
    }
    Ok(json!({ "path": rel, "url": url, "corpus_id": id, "existing": false }))
}

/// The copy of a paper that is in the folder already.
fn kept(s: &Shared, known: Option<&Paper>, url: &str) -> Option<Value> {
    let id = &known?.id;
    let rel = s.downloads.copy_in(&s.workspace, id)?;
    Some(json!({ "path": rel, "url": url, "corpus_id": id, "existing": true }))
}

/// Downloads a paper into `papers/` of the workspace. A paper that is
/// already there is not downloaded again.
pub async fn fetch(State(s): State<Shared>, Json(b): Json<FetchBody>) -> ApiResult<Value> {
    let (url, known) = {
        let c = s.corpus.read().map_err(ApiError::internal)?;
        match (&b.url, &b.corpus_id) {
            (Some(u), _) => {
                let known = c.resolve(u).cloned();
                // The page of a paper on SNARK Express stands for its PDF.
                let own = known.as_ref().filter(|_| kurt_corpus::snarkexpress::is_snark_express(u));
                let url = own.and_then(|p| p.pdf_url.clone()).or_else(|| paper_url(u)).ok_or_else(|| {
                    ApiError::BadRequest("give a URL, an ePrint number or an arXiv identifier".into())
                })?;
                (url, known)
            }
            (None, Some(id)) => {
                let p = c.get(id).ok_or_else(|| ApiError::NotFound(format!("no corpus paper `{id}`")))?;
                let url = p
                    .pdf_url
                    .clone()
                    .ok_or_else(|| ApiError::BadRequest(format!("no PDF is known for “{}”", p.title)))?;
                (url, Some(p.clone()))
            }
            _ => return Err(ApiError::BadRequest("give `url` or `corpus_id`".into())),
        }
    };
    let timeout = s.config.fetch_timeout;
    blocking(move || {
        if let Some(there) = kept(&s, known.as_ref(), &url) {
            return Ok(Json(there));
        }
        let f = kurt_corpus::file_fetcher(timeout);
        let bytes = kurt_corpus::download_pdf(f.as_ref(), &url).map_err(|e| {
            if e.host_unreachable() {
                ApiError::Unavailable(e.to_string())
            } else if e.a_person_may_get_it() {
                ApiError::Browser { message: e.to_string(), url: url.clone(), why: json!(e) }
            } else {
                ApiError::BadRequest(e.to_string())
            }
        })?;
        Ok(Json(keep(&s, known.as_ref(), &url, &bytes)?))
    })
    .await
}

#[derive(Debug, Deserialize)]
pub struct ReceivedQuery {
    /// Where the file came from.
    url: String,
    /// The corpus paper it is.
    #[serde(default)]
    corpus_id: Option<String>,
}

/// `POST /api/fs/received?url=...&corpus_id=...` with a PDF as the body: a
/// paper that somebody got in a browser, kept like a downloaded one.
pub async fn received(State(s): State<Shared>, Query(q): Query<ReceivedQuery>, body: Bytes) -> ApiResult<Value> {
    if !body.windows(5).take(1024).any(|w| w == b"%PDF-") {
        return Err(ApiError::BadRequest(kurt_corpus::FetchError::NotPdf.to_string()));
    }
    let known = {
        let c = s.corpus.read().map_err(ApiError::internal)?;
        q.corpus_id.as_deref().and_then(|id| c.get(id)).or_else(|| c.resolve(&q.url)).cloned()
    };
    blocking(move || {
        if let Some(there) = kept(&s, known.as_ref(), &q.url) {
            return Ok(Json(there));
        }
        Ok(Json(keep(&s, known.as_ref(), &q.url, &body)?))
    })
    .await
}

/// Copies the bundled example into `kurt-example/`.
pub async fn example(State(s): State<Shared>) -> ApiResult<Value> {
    blocking(move || {
        let dir = "kurt-example";
        let abs = s.workspace.resolve(dir)?;
        std::fs::create_dir_all(&abs).map_err(ApiError::internal)?;
        for (name, bytes) in EXAMPLE {
            let target = abs.join(name);
            // Never overwrite what the user may have edited.
            if !target.exists() {
                std::fs::write(&target, bytes).map_err(ApiError::internal)?;
            }
        }
        Ok(Json(json!({ "dir": dir, "open": format!("{dir}/paper.tex"), "files": EXAMPLE.map(|(n, _)| format!("{dir}/{n}")) })))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::{file_name, paper_url, plain};

    #[test]
    fn names_for_files() {
        assert_eq!(file_name("https://eprint.iacr.org/2016/260.pdf"), "ePrint 2016-260.pdf");
        assert_eq!(file_name("https://arxiv.org/pdf/2301.00001"), "arXiv 2301.00001.pdf");
        assert_eq!(file_name("https://example.org/a/My%20paper.pdf?download=1"), "My paper.pdf");
        assert_eq!(file_name("https://example.org/"), "example.org.pdf");
        assert_eq!(file_name("https://example.org/a/%2F"), "paper.pdf");
        assert_eq!(file_name("https://example.org/a/50%.pdf"), "50.pdf");
        assert_eq!(file_name("https://example.org/a/100%€ %a€"), "100 a.pdf");
        assert_eq!(plain("HyperNova: Recursive, non-uniform arguments"), "HyperNova Recursive non-uniform arguments");
        assert_eq!(plain(&"word ".repeat(30)).len(), 64);
        assert_eq!(plain("../.."), "");
    }

    #[test]
    fn identifiers_become_urls() {
        assert_eq!(paper_url("eprint 2016/260").as_deref(), Some("https://eprint.iacr.org/2016/260.pdf"));
        assert_eq!(paper_url("ePrint:2019/953").as_deref(), Some("https://eprint.iacr.org/2019/953.pdf"));
        assert_eq!(
            paper_url("https://eprint.iacr.org/2016/260").as_deref(),
            Some("https://eprint.iacr.org/2016/260.pdf")
        );
        assert_eq!(paper_url("arXiv:2301.00001").as_deref(), Some("https://arxiv.org/pdf/2301.00001"));
        assert_eq!(paper_url("2301.00001v2").as_deref(), Some("https://arxiv.org/pdf/2301.00001v2"));
        assert_eq!(paper_url("https://arxiv.org/abs/2301.00001").as_deref(), Some("https://arxiv.org/pdf/2301.00001"));
        assert_eq!(paper_url("https://example.org/x.pdf").as_deref(), Some("https://example.org/x.pdf"));
        assert_eq!(paper_url("one-way functions"), None);
        assert_eq!(paper_url("2016/260"), None);
    }
}
