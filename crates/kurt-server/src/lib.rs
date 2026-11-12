//! # kurt-server
//!
//! Kurt's local server: a JSON API over a workspace folder, the trusted
//! kernel, the knowledge base, paper analysis, LaTeX, the paper corpus and
//! the formal tools, and the interface embedded in the binary. It binds to
//! localhost by default and refuses cross-origin and rebinding requests
//! (see [`guard`]), because the API runs local programs.

pub mod api;
mod assets;
pub mod error;
pub mod guard;
pub mod layout;
pub mod memo;
pub mod workspace;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::Duration;

use axum::Router;
use axum::extract::State;
use axum::http::Uri;
use axum::response::Response;
use kurt_corpus::Corpus;
use kurt_formal::ToolStatus;
use kurt_kb::KnowledgeBase;

pub use guard::GuardConfig;
pub use workspace::Workspace;

#[derive(Clone, Debug)]
pub struct Config {
    pub addr: SocketAddr,
    /// Where Kurt keeps what it derives: builds, caches, the corpus, the
    /// trash.
    pub data_dir: PathBuf,
    /// The folder Kurt works in.
    pub workspace: PathBuf,
    /// Serve the interface from this directory instead of the embedded copy.
    pub web_dir: Option<PathBuf>,
    /// The paper site synced by default.
    pub corpus_url: String,
    /// The SNARK Express API origin, when it should not be discovered from
    /// the site's page.
    pub snark_express_api: Option<String>,
    /// Extra knowledge-base files (`.kl` rules, `.toml` concepts) to load.
    pub kb_extra: Option<PathBuf>,
    /// Accept requests for non-loopback host names.
    pub allow_remote: bool,
    pub fetch_timeout: Duration,
}

impl Config {
    /// A configuration whose workspace is the `desk` folder of `data_dir`.
    pub fn new(data_dir: PathBuf) -> Config {
        Config {
            addr: SocketAddr::from(([127, 0, 0, 1], 7878)),
            workspace: data_dir.join("desk"),
            data_dir,
            web_dir: None,
            corpus_url: kurt_corpus::SNARK_EXPRESS.to_string(),
            snark_express_api: kurt_corpus::snarkexpress::api_from_env(),
            kb_extra: None,
            allow_remote: false,
            fetch_timeout: Duration::from_secs(30),
        }
    }
}

#[derive(Debug)]
pub struct AppState {
    pub kb: Arc<KnowledgeBase>,
    pub corpus: RwLock<Corpus>,
    pub corpus_path: PathBuf,
    pub workspace: Workspace,
    /// Analyses of the documents being edited.
    pub memo: memo::Memo,
    /// The hypothesis-independent atlas, built on first use.
    pub atlas: OnceLock<api::atlas::AtlasBase>,
    /// Detected tools, cached because version probes take a while.
    pub tools: Mutex<Option<Vec<ToolStatus>>>,
    /// Installed TeX engines.
    pub engines: OnceLock<Vec<kurt_tex::Engine>>,
    /// The optional language-model oracle (proposals only, never trusted).
    pub oracle: Option<kurt_oracle::Oracle>,
    pub config: Config,
}

pub type Shared = Arc<AppState>;

/// Loads the knowledge base and the corpus and opens the workspace.
pub fn load_state(config: Config) -> anyhow::Result<AppState> {
    let kb = match &config.kb_extra {
        Some(dir) => KnowledgeBase::load_with_extra(dir)?,
        None => KnowledgeBase::load()?,
    };
    std::fs::create_dir_all(&config.data_dir)?;
    let corpus_path = config.data_dir.join("corpus.json");
    let corpus = Corpus::open(&corpus_path, &kb)?;
    corpus.save(&corpus_path)?;
    let workspace = Workspace::open(&config.workspace, &config.data_dir)?;
    Ok(AppState {
        kb: Arc::new(kb),
        corpus: RwLock::new(corpus),
        corpus_path,
        workspace,
        memo: memo::Memo::new(12),
        atlas: OnceLock::new(),
        tools: Mutex::new(None),
        engines: OnceLock::new(),
        oracle: kurt_oracle::Oracle::from_env(),
        config,
    })
}

async fn static_files(State(s): State<Shared>, uri: Uri) -> Response {
    assets::serve(s.config.web_dir.as_deref(), &uri)
}

pub fn router(state: Shared) -> Router {
    let guard_cfg = GuardConfig { allow_remote: state.config.allow_remote };
    api::routes()
        .fallback(static_files)
        .layer(axum::middleware::from_fn_with_state(guard_cfg, guard::guard))
        .with_state(state)
}

/// Serves until interrupted.
pub async fn serve(state: AppState) -> anyhow::Result<()> {
    let addr = state.config.addr;
    if !addr.ip().is_loopback() && !state.config.allow_remote {
        anyhow::bail!(
            "{addr} is not a loopback address; pass --allow-remote to serve on it (the API runs local tools)"
        );
    }
    let state = Arc::new(state);
    // Probe the tools and build the atlas in the background, so that the
    // first request for either is answered at once.
    let probe = state.clone();
    tokio::task::spawn_blocking(move || {
        probe.engines.get_or_init(kurt_tex::engine::detect);
        probe.atlas.get_or_init(|| api::atlas::build(&probe.kb));
        let found = kurt_formal::detect_all();
        if let Ok(mut t) = probe.tools.lock() {
            t.get_or_insert(found);
        }
    });
    let app = router(state.clone());
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!(
        "Kurt is listening on http://{} (workspace: {})",
        listener.local_addr()?,
        state.workspace.root().display()
    );
    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
