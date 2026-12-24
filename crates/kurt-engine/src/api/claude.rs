//! Kurt's access to Claude, and the explanations it asks for.
//!
//! Nothing is sent before a person asks for it, except questions that Kurt
//! cannot read, and those only if the person allowed it. One explanation at
//! a time is written for each window.

use std::sync::{Arc, OnceLock, PoisonError};
use std::time::Instant;

use axum::Json;
use axum::extract::State;
use kurt_oracle::explain::{Failure, Level, Paper, Progress, Wish};
use kurt_oracle::{Access, Oracle, OracleError};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::watch;

use crate::Shared;
use crate::error::{ApiError, ApiResult, blocking};
use crate::explain::{Known, Order, latex, name_for, pdf};
use crate::workspace::{self, sha256_hex};

/// What the person lets Kurt do with Claude, the same in all windows.
#[derive(Debug, Default)]
pub struct Claude {
    oracle: Option<Oracle>,
    /// Whether questions that Kurt cannot read go to Claude. Unless the
    /// person said so, only with a key that Kurt was started with.
    questions: Option<bool>,
}

impl Claude {
    pub fn from_env() -> Claude {
        Claude { oracle: Oracle::from_env(), questions: None }
    }

    /// Takes what the environment offers, unless the person gave a key. A
    /// login can have been made since, or have ended.
    fn look_around(&mut self) {
        if !matches!(&self.oracle, Some(o) if o.access == Access::Key) {
            self.oracle = Oracle::from_env();
        }
    }

    pub fn reach_with(&mut self, oracle: Oracle) {
        self.oracle = Some(oracle);
    }

    pub fn answers(&self) -> Option<Oracle> {
        let o = self.oracle.as_ref()?;
        self.questions.unwrap_or(matches!(o.access, Access::Variable(_))).then(|| o.clone())
    }

    fn describe(&self) -> Value {
        json!({
            "access": self.oracle.as_ref().map(|o| &o.access),
            "explains": self.oracle.as_ref().map(Oracle::explains),
            "reads": self.oracle.as_ref().map(Oracle::model),
            "questions": self.answers().is_some(),
        })
    }
}

fn with<T>(s: &Shared, f: impl FnOnce(&mut Claude) -> T) -> T {
    f(&mut s.claude().lock().unwrap_or_else(PoisonError::into_inner))
}

/// Who answers a question that Kurt cannot read, if anyone.
pub fn answers(s: &Shared) -> Option<Oracle> {
    with(s, |c| c.answers())
}

fn oracle(s: &Shared) -> Result<Oracle, ApiError> {
    with(s, |c| {
        c.look_around();
        c.oracle.clone()
    })
    .ok_or_else(|| ApiError::bad(OracleError::NotConfigured))
}

pub async fn access(State(s): State<Shared>) -> ApiResult<Value> {
    Ok(Json(with(&s, |c| {
        c.look_around();
        c.describe()
    })))
}

#[derive(Debug, Deserialize)]
pub struct AccessBody {
    /// A key, which is kept in memory only; the empty one goes back to what
    /// the environment offers.
    #[serde(default)]
    key: Option<String>,
    #[serde(default)]
    questions: Option<bool>,
}

pub async fn set_access(State(s): State<Shared>, Json(b): Json<AccessBody>) -> ApiResult<Value> {
    let given = b.key.as_deref().map(str::trim);
    let oracle = match given {
        Some(key) if !key.is_empty() => Some(Oracle::with_key(key).map_err(ApiError::bad)?),
        _ => None,
    };
    Ok(Json(with(&s, |c| {
        if given.is_some() {
            c.oracle = oracle;
            c.look_around();
        }
        c.questions = b.questions.or(c.questions);
        c.describe()
    })))
}

/// Whether Anthropic accepts the key or login. Costs nothing.
pub async fn check(State(s): State<Shared>) -> ApiResult<Value> {
    oracle(&s)?.check().await.map_err(ApiError::bad)?;
    Ok(Json(json!({ "ok": true })))
}

/// The paper in a file of the workspace, and what Kurt knows of it.
struct Found {
    paper: Paper,
    /// Its file, or the main file of the document that this one belongs to.
    path: String,
    known: Known,
    files: usize,
}

/// Reads a paper. What Kurt knows of it takes longer, and is only looked up
/// if `closely`.
fn find(s: &Shared, path: &str, closely: bool) -> Result<Found, ApiError> {
    let path = workspace::clean(path)?;
    if path.to_lowercase().ends_with(".pdf") {
        let bytes =
            std::fs::read(s.workspace.resolve(&path)?).map_err(|_| ApiError::NotFound(format!("no file `{path}`")))?;
        let known = if closely { Known::of_pdf(&s.kb, &bytes) } else { Known::default() };
        return Ok(Found { paper: pdf(bytes).map_err(ApiError::BadRequest)?, path, known, files: 1 });
    }
    let load = |p: &str| s.workspace.read_text(p);
    let o = super::tex::open(s, &path, &load)?;
    let source = kurt_tex::doc::Flat::build(&o.root, &o.root_text, &load).text;
    let known =
        if closely { Known::of_tex(&s.kb, &o.doc, &sha256_hex(source.as_bytes())[..16]) } else { Known::default() };
    Ok(Found { paper: latex(&o.doc, &source), path: o.root, known, files: o.doc.files.len() })
}

#[derive(Debug, Deserialize)]
pub struct PlanBody {
    path: String,
}

/// What would be sent, to whom, and what that costs. Sends nothing.
pub async fn plan(State(s): State<Shared>, Json(b): Json<PlanBody>) -> ApiResult<Value> {
    blocking(move || {
        let Found { paper, path, files, .. } = find(&s, &b.path, false)?;
        let sent = match &paper {
            Paper::Pdf { bytes, pages } => json!({ "kind": "pdf", "pages": pages, "bytes": bytes.len() }),
            Paper::Latex(text) => json!({ "kind": "latex", "files": files, "bytes": text.len() }),
        };
        let claude = with(&s, |c| {
            c.look_around();
            c.describe()
        });
        // The price does not depend on who pays.
        let estimate = kurt_oracle::explain::estimate(&paper);
        Ok(Json(json!({
            "path": path,
            "sent": sent,
            "claude": claude,
            "estimate": estimate.as_ref().ok(),
            "problem": estimate.as_ref().err(),
        })))
    })
    .await
}

/// An explanation that is being written, or the last one that was.
#[derive(Debug)]
pub struct Job {
    path: String,
    begun: Instant,
    progress: watch::Receiver<Progress>,
    stop: watch::Sender<bool>,
    /// What came of it, and after how many seconds.
    end: Arc<OnceLock<(Value, u64)>>,
}

impl Job {
    fn describe(&self) -> Value {
        let p = *self.progress.borrow();
        let end = self.end.get();
        let mut v = json!({
            "path": self.path,
            "running": end.is_none(),
            "stopping": end.is_none() && *self.stop.borrow(),
            "seconds": end.map_or_else(|| self.begun.elapsed().as_secs(), |(_, s)| *s),
            "phase": p.phase,
            "words": p.words,
            "corrections": p.corrections,
        });
        if let Some((Value::Object(end), _)) = end {
            for (k, x) in end {
                v[k] = x.clone();
            }
        }
        v
    }
}

fn running(s: &Shared) -> std::sync::MutexGuard<'_, Option<Job>> {
    s.explaining.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug, Deserialize)]
pub struct StartBody {
    path: String,
    #[serde(default)]
    level: Level,
    #[serde(default)]
    focus: String,
    #[serde(default)]
    language: String,
    /// The most that the person agreed to pay, in US dollars.
    #[serde(default)]
    most: Option<f64>,
}

pub async fn start(State(s): State<Shared>, Json(b): Json<StartBody>) -> ApiResult<Value> {
    let oracle = oracle(&s)?;
    let path = workspace::clean(&b.path)?;
    let (progress, seen) = watch::channel(Progress::default());
    let (stop, stopped) = watch::channel(false);
    let end = Arc::new(OnceLock::new());
    let job = Job { path: path.clone(), begun: Instant::now(), progress: seen, stop, end: end.clone() };
    let begun = job.begun;
    let shown = job.describe();
    {
        let mut slot = running(&s);
        if slot.as_ref().is_some_and(|j| j.end.get().is_none()) {
            return Err(ApiError::BadRequest("Claude is writing an explanation already".into()));
        }
        *slot = Some(job);
    }
    let wish = Wish { level: b.level, focus: b.focus, language: b.language };
    let state = s.clone();
    let work = async move {
        let reading = state.clone();
        let found =
            blocking(move || find(&reading, &path, true)).await.map_err(|e| json!({ "error": e.to_string() }))?;
        let file = found.path.rsplit('/').next().unwrap_or(&found.path).to_string();
        let order = Order { oracle, paper: found.paper, file, known: found.known, wish, most: b.most };
        let (done, document) = order.carry_out(&progress, stopped).await.map_err(|e| failed(&e))?;
        let written = write(&state, &found.path, &document);
        Ok(json!({
            "words": done.words,
            "corrections": done.corrections,
            "result": {
                "path": written.as_ref().ok(),
                "title": done.title,
                "check": done.check,
                "left": done.left.len(),
                "cut": done.cut,
                "missing": order.known.missing(&done.body),
            },
            "error": written.err(),
            "bill": done.bill,
        }))
    };
    // As a task of its own, so that whatever happens there comes to an end
    // that is seen.
    let work = tokio::spawn(work);
    tokio::spawn(async move {
        let result = match work.await {
            Ok(Ok(v)) | Ok(Err(v)) => v,
            Err(e) => json!({ "error": format!("something went wrong inside Kurt: {e}") }),
        };
        let _ = end.set((result, begun.elapsed().as_secs()));
    });
    Ok(Json(shown))
}

fn failed(e: &Failure) -> Value {
    let mut v = json!({ "error": e.to_string(), "bill": e.bill });
    match &e.why {
        OracleError::Dearer { tokens, most } => v["dearer"] = json!({ "tokens": tokens, "most": most }),
        OracleError::Stopped => v["stopped"] = json!(true),
        _ => {}
    }
    v
}

/// Puts the explanation beside its paper. It was paid for: when that does
/// not work, it is kept among Kurt's own files, and the error says where.
fn write(s: &Shared, paper: &str, document: &str) -> Result<String, String> {
    let (dir, file) = paper.rsplit_once('/').unwrap_or(("", paper));
    let turn = workspace::turn();
    let beside = s.workspace.free_name(dir, &name_for(file)).and_then(|rel| {
        turn.write(&s.workspace.resolve(&rel)?, document.as_bytes()).map_err(ApiError::internal)?;
        Ok(rel)
    });
    let why = match beside {
        Ok(rel) => return Ok(rel),
        Err(e) => e.to_string(),
    };
    let kept = s.config.data_dir.join("unsaved").join(format!(
        "{}-{}",
        chrono::Local::now().format("%Y%m%d-%H%M%S"),
        name_for(file)
    ));
    match turn.write(&kept, document.as_bytes()) {
        Ok(_) => {
            Err(format!("the explanation could not be written beside the paper ({why}); it is in {}", kept.display()))
        }
        Err(_) => Err(format!("the explanation could not be written: {why}")),
    }
}

pub async fn state(State(s): State<Shared>) -> ApiResult<Value> {
    Ok(Json(running(&s).as_ref().map_or(Value::Null, Job::describe)))
}

pub async fn stop(State(s): State<Shared>) -> ApiResult<Value> {
    let slot = running(&s);
    let Some(job) = slot.as_ref() else { return Ok(Json(Value::Null)) };
    let _ = job.stop.send(true);
    Ok(Json(job.describe()))
}
