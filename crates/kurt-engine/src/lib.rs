//! # kurt-engine
//!
//! Kurt's engine: one API over a workspace folder, the trusted kernel, the
//! knowledge base, paper analysis, LaTeX, the paper corpus and the formal
//! tools. The macOS application drives it in process, through
//! [`Engine::request`] (and the C interface of `kurt-ffi`): requests are
//! routed to the same handlers a web server would use, with no socket in
//! between, so every answer is the JSON the handlers produce.
//!
//! Several engines can be open at once, one per workspace window. The
//! knowledge base, the corpus, the atlas and the tool probes do not depend
//! on the folder and are loaded once per process and data directory.

pub mod api;
pub mod downloads;
pub mod error;
pub mod explain;
pub mod layout;
pub mod memo;
pub mod merge;
pub mod shelf;
pub mod workspace;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, RwLock};
use std::time::{Duration, SystemTime};

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use http_body_util::BodyExt;
use kurt_corpus::Corpus;
use kurt_formal::ToolStatus;
use kurt_kb::KnowledgeBase;
use tower::ServiceExt;

pub use workspace::Workspace;

#[derive(Clone, Debug)]
pub struct Config {
    /// Where Kurt keeps what it derives: builds, caches, the corpus, the
    /// trash.
    pub data_dir: PathBuf,
    /// The folder Kurt works in.
    pub workspace: PathBuf,
    /// The paper site synced by default.
    pub corpus_url: String,
    /// The SNARK Express API origin, when it should not be discovered from
    /// the site's page.
    pub snark_express_api: Option<String>,
    /// Extra knowledge-base files (`.kl` rules, `.toml` concepts) to load.
    pub kb_extra: Option<PathBuf>,
    pub fetch_timeout: Duration,
}

impl Config {
    /// A configuration whose workspace is the `desk` folder of `data_dir`.
    pub fn new(data_dir: PathBuf) -> Config {
        Config {
            workspace: data_dir.join("desk"),
            data_dir,
            corpus_url: kurt_corpus::SNARK_EXPRESS.to_string(),
            snark_express_api: kurt_corpus::snarkexpress::api_from_env(),
            kb_extra: None,
            fetch_timeout: Duration::from_secs(30),
        }
    }
}

/// When a file was last written.
pub(crate) fn modified(path: &std::path::Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// What does not depend on the workspace, shared by every engine of the
/// process that uses the same data directory and knowledge base.
#[derive(Debug)]
pub struct Library {
    pub kb: Arc<KnowledgeBase>,
    pub corpus: RwLock<Corpus>,
    pub corpus_path: PathBuf,
    /// Held while the corpus is being changed, so that no change is lost
    /// to another. Readers do not need it. It keeps the time of the file as
    /// this process last read or wrote it.
    changing: Mutex<Option<SystemTime>>,
    pub downloads: downloads::Downloads,
    /// The hypothesis-independent atlas, built on first use.
    pub atlas: OnceLock<api::atlas::AtlasBase>,
    /// Detected tools, cached because version probes take a while.
    pub tools: Mutex<Option<Vec<ToolStatus>>>,
    /// Installed TeX engines.
    pub engines: OnceLock<Vec<kurt_tex::Engine>>,
    claude: OnceLock<Mutex<api::claude::Claude>>,
}

impl Library {
    fn load(config: &Config) -> anyhow::Result<Library> {
        let kb = match &config.kb_extra {
            Some(dir) => KnowledgeBase::load_with_extra(dir)?,
            None => KnowledgeBase::load()?,
        };
        std::fs::create_dir_all(&config.data_dir)?;
        let corpus_path = config.data_dir.join("corpus.json");
        // Kurt opens without its library if need be.
        let (corpus, trouble) = Corpus::recover(&corpus_path, &kb);
        let trouble = trouble.or_else(|| corpus.save(&corpus_path).err().map(|e| e.to_string()));
        let saved = match trouble {
            None => modified(&corpus_path),
            // The file, if there is one, is looked at again before a sync.
            Some(e) => {
                tracing::warn!("the library: {e}");
                None
            }
        };
        Ok(Library {
            kb: Arc::new(kb),
            corpus: RwLock::new(corpus),
            corpus_path,
            changing: Mutex::new(saved),
            downloads: downloads::Downloads::open(config.data_dir.join("downloads.json")),
            atlas: OnceLock::new(),
            tools: Mutex::new(None),
            engines: OnceLock::new(),
            claude: OnceLock::new(),
        })
    }

    /// Kurt's access to Claude, looked for on first use.
    pub(crate) fn claude(&self) -> &Mutex<api::claude::Claude> {
        self.claude.get_or_init(|| Mutex::new(api::claude::Claude::from_env()))
    }

    /// Gives Kurt a way to Claude other than that of the environment, as for
    /// tests.
    pub fn reach_claude_with(&self, oracle: kurt_oracle::Oracle) {
        self.claude().lock().unwrap_or_else(PoisonError::into_inner).reach_with(oracle);
    }

    /// Waits for the turn to change the corpus. A request that failed on its
    /// way leaves the corpus as it was, so its turn is simply over.
    pub fn turn(&self) -> MutexGuard<'_, Option<SystemTime>> {
        self.changing.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The library for a configuration, loaded on first use.
    pub fn shared(config: &Config) -> anyhow::Result<Arc<Library>> {
        type Key = (PathBuf, Option<PathBuf>);
        static LIBRARIES: OnceLock<Mutex<HashMap<Key, Arc<Library>>>> = OnceLock::new();
        let key = (config.data_dir.clone(), config.kb_extra.clone());
        let map = LIBRARIES.get_or_init(|| Mutex::new(HashMap::new()));
        // Loading takes a moment; holding the lock meanwhile means two
        // windows opening together load it once.
        let mut map = map.lock().map_err(|_| anyhow::anyhow!("the library lock is poisoned"))?;
        if let Some(lib) = map.get(&key) {
            return Ok(lib.clone());
        }
        let lib = Arc::new(Library::load(config)?);
        map.insert(key, lib.clone());
        Ok(lib)
    }

    /// Probes the tools and builds the atlas, so that the first request
    /// for either is answered at once.
    pub fn warm_up(&self) {
        self.engines.get_or_init(kurt_tex::engine::detect);
        self.atlas.get_or_init(|| api::atlas::build(&self.kb));
        let found = kurt_formal::detect_all();
        if let Ok(mut t) = self.tools.lock() {
            t.get_or_insert(found);
        }
    }
}

#[derive(Debug)]
pub struct AppState {
    pub library: Arc<Library>,
    pub workspace: Workspace,
    /// Analyses of the documents being edited.
    pub memo: memo::Memo,
    /// Their `.bib` files.
    pub shelf: shelf::Shelf,
    /// The explanation that Claude writes, or the last one it wrote.
    pub explaining: Mutex<Option<api::claude::Job>>,
    pub config: Config,
}

impl std::ops::Deref for AppState {
    type Target = Library;
    fn deref(&self) -> &Library {
        &self.library
    }
}

pub type Shared = Arc<AppState>;

/// Loads (or reuses) the library and opens the workspace.
pub fn load_state(config: Config) -> anyhow::Result<AppState> {
    let library = Library::shared(&config)?;
    let workspace = Workspace::open(&config.workspace, &config.data_dir)?;
    Ok(AppState {
        library,
        workspace,
        memo: memo::Memo::new(12),
        shelf: shelf::Shelf::default(),
        explaining: Mutex::new(None),
        config,
    })
}

pub fn router(state: Shared) -> Router {
    api::routes().with_state(state)
}

/// The answer to a request.
#[derive(Debug)]
pub struct Reply {
    pub status: u16,
    /// Header names in lower case.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Reply {
    fn error(status: u16, message: &str) -> Reply {
        Reply {
            status,
            headers: vec![("content-type".into(), "application/json".into())],
            body: serde_json::json!({ "error": message }).to_string().into_bytes(),
        }
    }
}

/// An open workspace with its own runtime, answering requests in process.
#[derive(Debug)]
pub struct Engine {
    runtime: tokio::runtime::Runtime,
    router: Router,
    state: Shared,
}

impl Engine {
    pub fn open(config: Config) -> anyhow::Result<Engine> {
        let state = Arc::new(load_state(config)?);
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .thread_name("kurt-engine")
            .enable_all()
            .build()?;
        let lib = state.library.clone();
        runtime.spawn_blocking(move || lib.warm_up());
        Ok(Engine { runtime, router: router(state.clone()), state })
    }

    pub fn state(&self) -> &Shared {
        &self.state
    }

    /// Answers one request. `uri` is a path with its query, such as
    /// `/api/fs/read?path=paper.tex`. Safe to call from several threads at
    /// once; blocks the calling thread until the answer is ready.
    pub fn request(&self, method: &str, uri: &str, headers: &[(String, String)], body: Vec<u8>) -> Reply {
        let Ok(method) = Method::from_bytes(method.as_bytes()) else {
            return Reply::error(StatusCode::BAD_REQUEST.as_u16(), "unknown method");
        };
        let mut req = Request::builder().method(method).uri(uri);
        let mut typed = false;
        for (k, v) in headers {
            typed |= k.eq_ignore_ascii_case("content-type");
            req = req.header(k.as_str(), v.as_str());
        }
        if !typed && body.first().is_some_and(|b| *b == b'{' || *b == b'[') {
            req = req.header("content-type", "application/json");
        }
        let req = match req.body(Body::from(body)) {
            Ok(r) => r,
            Err(e) => return Reply::error(StatusCode::BAD_REQUEST.as_u16(), &e.to_string()),
        };
        let router = self.router.clone();
        self.runtime.block_on(async move {
            let res = match router.oneshot(req).await {
                Ok(r) => r,
                Err(e) => match e {},
            };
            let status = res.status().as_u16();
            let headers = res
                .headers()
                .iter()
                .filter_map(|(k, v)| v.to_str().ok().map(|v| (k.as_str().to_string(), v.to_string())))
                .collect();
            match res.into_body().collect().await {
                Ok(b) => Reply { status, headers, body: b.to_bytes().to_vec() },
                Err(e) => Reply::error(500, &e.to_string()),
            }
        })
    }
}
