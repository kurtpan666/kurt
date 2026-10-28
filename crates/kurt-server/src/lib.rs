//! # kurt-server
//!
//! Kurt's local web server: a JSON API over the trusted kernel, the
//! knowledge base, paper analysis, the paper corpus and the formal tools,
//! and the web interface embedded in the binary. It binds to localhost by
//! default and refuses cross-origin and rebinding requests (see [`guard`]),
//! because the API runs local proof assistants.

pub mod api;
mod assets;
pub mod error;
pub mod guard;
pub mod layout;
pub mod store;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use axum::Router;
use axum::extract::State;
use axum::http::Uri;
use axum::response::Response;
use kurt_corpus::Corpus;
use kurt_formal::ToolStatus;
use kurt_kb::KnowledgeBase;

pub use guard::GuardConfig;

#[derive(Clone, Debug)]
pub struct Config {
    pub addr: SocketAddr,
    /// Where papers, the corpus cache and settings live.
    pub data_dir: PathBuf,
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
    pub fn new(data_dir: PathBuf) -> Config {
        Config {
            addr: SocketAddr::from(([127, 0, 0, 1], 7878)),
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
    pub papers: store::PaperStore,
    /// Detected tools, cached because version probes take a while.
    pub tools: Mutex<Option<Vec<ToolStatus>>>,
    /// The optional language-model oracle (proposals only, never trusted).
    pub oracle: Option<kurt_oracle::Oracle>,
    pub config: Config,
}

pub type Shared = Arc<AppState>;

/// Loads the knowledge base, the corpus and the paper store.
pub fn load_state(config: Config) -> anyhow::Result<AppState> {
    let kb = match &config.kb_extra {
        Some(dir) => KnowledgeBase::load_with_extra(dir)?,
        None => KnowledgeBase::load()?,
    };
    std::fs::create_dir_all(&config.data_dir)?;
    let corpus_path = config.data_dir.join("corpus.json");
    let corpus = Corpus::open(&corpus_path, &kb)?;
    corpus.save(&corpus_path)?;
    let papers = store::PaperStore::open(&config.data_dir.join("papers"))?;
    Ok(AppState {
        kb: Arc::new(kb),
        corpus: RwLock::new(corpus),
        corpus_path,
        papers,
        tools: Mutex::new(None),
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
    // Probe the formal tools once in the background; the interface shows
    // the count when it is ready.
    let probe = state.clone();
    tokio::task::spawn_blocking(move || {
        let found = kurt_formal::detect_all();
        if let Ok(mut t) = probe.tools.lock() {
            t.get_or_insert(found);
        }
    });
    let app = router(state);
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!("Kurt is listening on http://{}", listener.local_addr()?);
    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
