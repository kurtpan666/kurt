//! Game-hopping proofs, protocol models and the formal tools.

use std::time::Duration;

use axum::Json;
use axum::extract::{Path, Query, State};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::Shared;
use crate::error::{ApiError, ApiResult, blocking};

/// Example sources shipped with Kurt.
pub const GAME_EXAMPLES: [(&str, &str); 5] = [
    ("elgamal.hop", include_str!("../../../../examples/games/elgamal.hop")),
    ("prf_encryption.hop", include_str!("../../../../examples/games/prf_encryption.hop")),
    ("encrypt_then_mac.hop", include_str!("../../../../examples/games/encrypt_then_mac.hop")),
    ("fiat_shamir_sumcheck.hop", include_str!("../../../../examples/games/fiat_shamir_sumcheck.hop")),
    ("complexity_leveraging.hop", include_str!("../../../../examples/games/complexity_leveraging.hop")),
];

pub const PROTOCOL_EXAMPLES: [(&str, &str); 3] = [
    ("signed_dh.anb", include_str!("../../../../examples/protocols/signed_dh.anb")),
    ("needham_schroeder_lowe.anb", include_str!("../../../../examples/protocols/needham_schroeder_lowe.anb")),
    ("needham_schroeder.anb", include_str!("../../../../examples/protocols/needham_schroeder.anb")),
];

pub async fn game_examples() -> ApiResult<Value> {
    Ok(Json(json!(GAME_EXAMPLES.iter().map(|(n, s)| json!({ "name": n, "source": s })).collect::<Vec<_>>())))
}

pub async fn protocol_examples() -> ApiResult<Value> {
    Ok(Json(json!(PROTOCOL_EXAMPLES.iter().map(|(n, s)| json!({ "name": n, "source": s })).collect::<Vec<_>>())))
}

#[derive(Debug, Deserialize)]
pub struct SourceBody {
    source: String,
}

pub async fn check_games(Json(b): Json<SourceBody>) -> ApiResult<Value> {
    if b.source.len() > 200_000 {
        return Err(ApiError::BadRequest("the source is too long".into()));
    }
    let reports =
        kurt_games::check_source(&b.source).map_err(|e| ApiError::Source { line: e.line, message: e.message })?;
    Ok(Json(json!({ "reports": reports })))
}

pub async fn compile_protocol(Json(b): Json<SourceBody>) -> ApiResult<Value> {
    if b.source.len() > 100_000 {
        return Err(ApiError::BadRequest("the source is too long".into()));
    }
    let models =
        kurt_formal::compile_protocol(&b.source).map_err(|e| ApiError::Source { line: e.line, message: e.message })?;
    // The message sequence for the chart.
    let p =
        kurt_formal::protocol::parse(&b.source).map_err(|e| ApiError::Source { line: e.line, message: e.message })?;
    let messages: Vec<Value> = p
        .messages
        .iter()
        .map(|m| json!({ "from": m.from, "to": m.to, "term": m.term.to_string(), "line": m.line }))
        .collect();
    let goals: Vec<String> = p
        .goals
        .iter()
        .map(|g| match g {
            kurt_formal::protocol::Goal::Secret { term, roles, .. } => {
                if roles.is_empty() {
                    format!("secrecy of {term}")
                } else {
                    format!("secrecy of {term} for {}", roles.join(", "))
                }
            }
            kurt_formal::protocol::Goal::Authenticate { from, to, term, .. } => {
                format!("{to} authenticates {from} on {term}")
            }
        })
        .collect();
    Ok(Json(json!({ "models": models, "roles": p.roles, "messages": messages, "goals": goals })))
}

#[derive(Debug, Deserialize)]
pub struct ToolsQuery {
    #[serde(default)]
    refresh: bool,
}

pub async fn tools(State(s): State<Shared>, Query(q): Query<ToolsQuery>) -> ApiResult<Value> {
    let cached = if q.refresh { None } else { s.tools.lock().map_err(ApiError::internal)?.clone() };
    let status = match cached {
        Some(st) => st,
        None => {
            let st = blocking(|| Ok(kurt_formal::detect_all())).await?;
            *s.tools.lock().map_err(ApiError::internal)? = Some(st.clone());
            st
        }
    };
    let list: Vec<Value> = kurt_formal::TOOLS
        .iter()
        .map(|t| {
            let st = status.iter().find(|x| x.id == t.id);
            json!({
                "tool": t,
                "status": st,
                "runnable": !t.run_args.is_empty(),
                "template": kurt_formal::templates::template(t.id).is_some(),
            })
        })
        .collect();
    Ok(Json(json!(list)))
}

pub async fn template(Path(id): Path<String>) -> ApiResult<Value> {
    let (file, text) =
        kurt_formal::templates::template(&id).ok_or_else(|| ApiError::NotFound(format!("no template for `{id}`")))?;
    Ok(Json(json!({ "tool": id, "file": file, "text": text })))
}

#[derive(Debug, Deserialize)]
pub struct RunFile {
    name: String,
    content: String,
}

#[derive(Debug, Deserialize)]
pub struct RunBody {
    /// The tool; by default the one for the file's extension.
    #[serde(default)]
    tool: Option<String>,
    /// A file of the workspace to check...
    #[serde(default)]
    path: Option<String>,
    /// ...with the editor's text when it has not been saved.
    #[serde(default)]
    text: Option<String>,
    /// Or files given directly, with the one to check.
    #[serde(default)]
    files: Vec<RunFile>,
    #[serde(default)]
    main: Option<String>,
    #[serde(default)]
    timeout_secs: Option<u64>,
}

/// Runs an installed tool on files written to a fresh temporary directory.
pub async fn run(State(s): State<Shared>, Json(b): Json<RunBody>) -> ApiResult<Value> {
    let timeout = Duration::from_secs(b.timeout_secs.unwrap_or(120).clamp(1, 1800));
    let (tool, files, main) = match &b.path {
        Some(path) => {
            let rel = crate::workspace::clean(path)?;
            let name = rel.rsplit('/').next().unwrap_or(&rel).to_string();
            let ext = name.rsplit('.').next().unwrap_or("");
            let tool = b
                .tool
                .clone()
                .or_else(|| crate::workspace::tool_for_extension(ext).map(str::to_string))
                .ok_or_else(|| ApiError::BadRequest(format!("no tool is known for `.{ext}` files")))?;
            let content = match b.text.clone() {
                Some(t) => t,
                None => s.workspace.read_text(&rel).ok_or_else(|| ApiError::NotFound(format!("no file `{rel}`")))?,
            };
            (tool, vec![(name.clone(), content)], name)
        }
        None => {
            let tool = b.tool.clone().ok_or_else(|| ApiError::BadRequest("give `tool` or `path`".into()))?;
            let main = b.main.clone().ok_or_else(|| ApiError::BadRequest("give `main`".into()))?;
            (tool, b.files.into_iter().map(|f| (f.name, f.content)).collect(), main)
        }
    };
    if files.iter().map(|f| f.1.len()).sum::<usize>() > 5_000_000 {
        return Err(ApiError::BadRequest("the files are too large".into()));
    }
    let result = blocking(move || {
        kurt_formal::run_tool(&tool, &files, &main, timeout).map_err(|e| match e {
            kurt_formal::RunError::NotInstalled(..) => ApiError::Unavailable(e.to_string()),
            kurt_formal::RunError::UnknownTool(_) => ApiError::NotFound(e.to_string()),
            other => ApiError::bad(other),
        })
    })
    .await?;
    Ok(Json(json!(result)))
}
