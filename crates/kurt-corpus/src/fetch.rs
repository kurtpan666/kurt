//! Fetching: an HTTP client behind a small trait (so discovery is testable
//! offline), endpoint discovery for a paper site, metadata enrichment from
//! arXiv and ePrint landing pages, and PDF download.

use std::collections::BTreeMap;
use std::time::Duration;

use serde::Serialize;

use crate::normalize::{self, host_of, resolve_url};
use crate::paper::{Paper, looks_placeholder};
use crate::parse::{Format, Parsed, parse_document};
use crate::snarkexpress::{Concern, Tag};

pub const USER_AGENT: &str = concat!(
    "Kurt/",
    env!("CARGO_PKG_VERSION"),
    " (cryptographic research assistant; +https://github.com/kurtpan666/kurt)"
);

/// The default paper source.
pub const SNARK_EXPRESS: &str = "https://news.snark.express";

/// Paths tried when a site does not advertise its feeds.
pub const WELL_KNOWN: [&str; 24] = [
    "/rss.xml",
    "/feed.xml",
    "/atom.xml",
    "/index.xml",
    "/feed",
    "/rss",
    "/feed.json",
    "/feed/",
    "/rss/",
    "/api/papers",
    "/api/v1/papers",
    "/api/posts",
    "/api/items",
    "/api/stories",
    "/api/feed",
    "/papers.json",
    "/data.json",
    "/index.json",
    "/items.json",
    "/posts.json",
    "/hottest.json",
    "/newest.json",
    "/newest.rss",
    "/papers",
];

#[derive(Clone, Debug)]
pub struct Fetched {
    /// The final URL after redirects.
    pub url: String,
    pub status: u16,
    pub content_type: Option<String>,
    pub body: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, thiserror::Error)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FetchError {
    #[error(
        "{host} could not be resolved; if Kurt runs in a sandbox, the domain has to be allowed by its network policy"
    )]
    HostNotFound { host: String },
    #[error(
        "the network proxy refused the connection to {host} ({detail}); the domain is probably not allowed by the network policy"
    )]
    Blocked { host: String, detail: String },
    #[error("timed out")]
    Timeout,
    #[error("connection failed: {detail}")]
    Connection { detail: String },
    #[error("HTTP status {status}")]
    Status { status: u16 },
    #[error("{host} asks for fewer requests; try again in {seconds} seconds")]
    RateLimited { host: String, seconds: u64 },
    #[error("the response exceeds {limit} bytes")]
    TooLarge { limit: u64 },
    #[error("not a PDF document")]
    NotPdf,
    #[error(
        "{host} asks for a browser check before serving files to programs; open the link in your browser, save the PDF, and drop it into Kurt"
    )]
    Challenged { host: String },
    #[error("networking is disabled in this build")]
    Disabled,
    #[error("{detail}")]
    Other { detail: String },
}

impl FetchError {
    /// Errors that make retrying other paths on the same host pointless.
    pub fn host_unreachable(&self) -> bool {
        matches!(
            self,
            FetchError::HostNotFound { .. }
                | FetchError::Blocked { .. }
                | FetchError::Connection { .. }
                | FetchError::Timeout
        )
    }

    /// The site may still give the file to a person in a browser: it checks
    /// who asks, wants somebody to sign in, or answers with a page that
    /// leads to the file.
    pub fn a_person_may_get_it(&self) -> bool {
        matches!(
            self,
            FetchError::Challenged { .. } | FetchError::NotPdf | FetchError::Status { status: 401 | 402 | 403 | 406 }
        )
    }

    /// How long to wait before the same request may succeed: the server said
    /// so, or it is restarting.
    pub fn retry_after(&self) -> Option<Duration> {
        match self {
            FetchError::RateLimited { seconds, .. } => Some(Duration::from_secs(*seconds)),
            FetchError::Status { status: 502..=504 } => Some(Duration::from_secs(3)),
            _ => None,
        }
    }
}

pub trait Fetcher: Send + Sync {
    fn get(&self, url: &str) -> Result<Fetched, FetchError>;
}

#[cfg(feature = "net")]
pub use http::HttpFetcher;

#[cfg(feature = "net")]
mod http {
    use std::time::Duration;

    use ureq::ResponseExt;
    use ureq::config::ConfigBuilder;
    use ureq::tls::{RootCerts, TlsConfig};
    use ureq::typestate::AgentScope;

    use super::{FetchError, Fetched, Fetcher, USER_AGENT};
    use crate::normalize::host_of;

    /// The blocking HTTP client (honours `HTTPS_PROXY` and `NO_PROXY`, and
    /// trusts the platform's certificate store).
    #[derive(Debug, Clone)]
    pub struct HttpFetcher {
        agent: ureq::Agent,
        limit: u64,
    }

    fn settings() -> ConfigBuilder<AgentScope> {
        ureq::Agent::config_builder()
            .http_status_as_error(false)
            .user_agent(USER_AGENT)
            .tls_config(TlsConfig::builder().root_certs(RootCerts::PlatformVerifier).build())
    }

    impl HttpFetcher {
        pub fn new(timeout: Duration) -> HttpFetcher {
            let config = settings().timeout_global(Some(timeout)).build();
            HttpFetcher { agent: config.into(), limit: 64 << 20 }
        }

        /// For files, which may be large and the connection slow: they take
        /// the time they need, as long as something keeps coming.
        pub fn for_files(patience: Duration) -> HttpFetcher {
            let config = settings()
                .timeout_global(Some(patience.max(Duration::from_secs(600))))
                .timeout_resolve(Some(patience))
                .timeout_connect(Some(patience))
                .timeout_recv_response(Some(patience))
                .timeout_per_read(Some(patience))
                .build();
            HttpFetcher { agent: config.into(), limit: 256 << 20 }
        }

        /// Maximum response size in bytes.
        pub fn with_limit(mut self, limit: u64) -> HttpFetcher {
            self.limit = limit;
            self
        }
    }

    fn classify(url: &str, e: ureq::Error) -> FetchError {
        let host = host_of(url);
        match e {
            ureq::Error::HostNotFound => FetchError::HostNotFound { host },
            ureq::Error::ConnectProxyFailed(detail) => FetchError::Blocked { host, detail },
            ureq::Error::Timeout(_) => FetchError::Timeout,
            ureq::Error::ConnectionFailed => FetchError::Connection { detail: "connection failed".into() },
            ureq::Error::StatusCode(status) => FetchError::Status { status },
            ureq::Error::BodyExceedsLimit(limit) => FetchError::TooLarge { limit },
            ureq::Error::Io(io) => {
                let detail = io.to_string();
                if detail.contains("failed to lookup") || detail.contains("Name or service not known") {
                    FetchError::HostNotFound { host }
                } else {
                    FetchError::Connection { detail }
                }
            }
            other => FetchError::Other { detail: other.to_string() },
        }
    }

    impl Fetcher for HttpFetcher {
        fn get(&self, url: &str) -> Result<Fetched, FetchError> {
            let mut res = self
                .agent
                .get(url)
                .header(
                    "Accept",
                    "application/rss+xml, application/atom+xml, application/feed+json, application/json;q=0.9, text/html;q=0.8, */*;q=0.5",
                )
                .call()
                .map_err(|e| classify(url, e))?;
            let status = res.status().as_u16();
            let final_url = res.get_uri().to_string();
            let header = |name: &str| res.headers().get(name).and_then(|v| v.to_str().ok()).map(String::from);
            let content_type = header("content-type");
            if status == 429 {
                // Seconds, in both; a date in Retry-After is read as a minute.
                let seconds = header("retry-after").or_else(|| header("ratelimit-reset"));
                let seconds = seconds.map_or(60, |s| s.trim().parse().unwrap_or(60));
                return Err(FetchError::RateLimited { host: host_of(&final_url), seconds });
            }
            let body = res.body_mut().with_config().limit(self.limit).read_to_vec().map_err(|e| classify(url, e))?;
            if status >= 400 {
                if super::is_challenge(&body) {
                    return Err(FetchError::Challenged { host: host_of(&final_url) });
                }
                return Err(FetchError::Status { status });
            }
            Ok(Fetched { url: final_url, status, content_type, body })
        }
    }
}

/// A fetcher for builds without networking.
#[derive(Debug, Clone, Copy, Default)]
pub struct Offline;

impl Fetcher for Offline {
    fn get(&self, _url: &str) -> Result<Fetched, FetchError> {
        Err(FetchError::Disabled)
    }
}

/// The default fetcher: HTTP when built with networking.
pub fn default_fetcher(timeout: Duration) -> Box<dyn Fetcher> {
    #[cfg(feature = "net")]
    {
        Box::new(HttpFetcher::new(timeout))
    }
    #[cfg(not(feature = "net"))]
    {
        let _ = timeout;
        Box::new(Offline)
    }
}

/// The fetcher for papers: HTTP when built with networking. `patience` is
/// how long nothing may come.
pub fn file_fetcher(patience: Duration) -> Box<dyn Fetcher> {
    #[cfg(feature = "net")]
    {
        Box::new(HttpFetcher::for_files(patience))
    }
    #[cfg(not(feature = "net"))]
    {
        default_fetcher(patience)
    }
}

// ----------------------------------------------------------------- discovery

#[derive(Clone, Debug)]
pub struct SyncOptions {
    /// Follow `next` links at most this many times per endpoint.
    pub max_pages: usize,
    /// Probe well-known feed paths when the site advertises none.
    pub probe_well_known: bool,
    /// Stop after this many papers.
    pub max_papers: usize,
    /// The pause between requests made one after another. Zero, as in tests,
    /// also means not to wait when a server asks for it.
    pub pace: Duration,
}

impl Default for SyncOptions {
    fn default() -> Self {
        SyncOptions { max_pages: 5, probe_well_known: true, max_papers: 50_000, pace: Duration::from_millis(650) }
    }
}

/// One request made during a sync.
#[derive(Clone, Debug, Serialize)]
pub struct Attempt {
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format: Option<Format>,
    pub papers: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<FetchError>,
}

/// The outcome of syncing one site.
#[derive(Clone, Debug, Serialize)]
pub struct SiteSync {
    pub base: String,
    pub source: String,
    /// The endpoint that produced the papers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format: Option<Format>,
    pub reachable: bool,
    pub papers: Vec<Paper>,
    pub attempts: Vec<Attempt>,
    /// The papers are the site's own records, read through its API rather
    /// than from a feed: they replace what it said before.
    pub curated: bool,
    /// How many papers the site has, when it says so.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<usize>,
    /// Every paper of the site was received, so one that is missing here is
    /// no longer listed there.
    pub complete: bool,
    /// Every relation between those papers was received.
    pub relations_complete: bool,
    /// What could not be received, in words.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    /// The site's tag taxonomy, when it has one.
    #[serde(skip)]
    pub tags: Option<Vec<Tag>>,
    /// Its unanswered questions, when it keeps them.
    #[serde(skip)]
    pub concerns: Option<Vec<Concern>>,
}

impl SiteSync {
    pub fn new(base: &str, source: &str) -> SiteSync {
        SiteSync {
            base: base.to_string(),
            source: source.to_string(),
            endpoint: None,
            format: None,
            reachable: false,
            papers: Vec::new(),
            attempts: Vec::new(),
            curated: false,
            total: None,
            complete: false,
            relations_complete: false,
            warnings: Vec::new(),
            tags: None,
            concerns: None,
        }
    }

    /// Why nothing, or not everything, was received.
    pub fn problem(&self) -> Option<String> {
        if self.papers.is_empty() {
            Some(self.summary())
        } else {
            (!self.warnings.is_empty()).then(|| self.warnings.join("; "))
        }
    }

    /// A one-line account for logs and the interface.
    pub fn summary(&self) -> String {
        if !self.reachable {
            let why = self
                .attempts
                .iter()
                .find_map(|a| a.error.as_ref())
                .map(|e| e.to_string())
                .unwrap_or_else(|| "unreachable".into());
            return format!("{}: {why}", self.source);
        }
        match &self.endpoint {
            Some(e) => format!("{}: {} papers from {e}", self.source, self.papers.len()),
            None if self.papers.is_empty() => {
                format!("{}: reachable, but no paper feed or paper links were found", self.source)
            }
            None => format!("{}: {} papers from links on the page", self.source, self.papers.len()),
        }
    }
}

fn fetch_parsed(f: &dyn Fetcher, url: &str, source: &str) -> (Attempt, Option<Parsed>) {
    match f.get(url) {
        Ok(r) => {
            let body = String::from_utf8_lossy(&r.body);
            let parsed = parse_document(&body, r.content_type.as_deref(), &r.url, source);
            (
                Attempt { url: url.to_string(), format: Some(parsed.format), papers: parsed.papers.len(), error: None },
                Some(parsed),
            )
        }
        Err(e) => (Attempt { url: url.to_string(), format: None, papers: 0, error: Some(e) }, None),
    }
}

fn is_feed(format: Format) -> bool {
    !matches!(format, Format::Html | Format::Unknown)
}

/// Collects papers from a site: the page itself, the feeds it advertises,
/// well-known feed and API paths, and finally the paper links on the page.
pub fn sync_site(f: &dyn Fetcher, base: &str, opts: &SyncOptions) -> SiteSync {
    let base = base.trim().trim_end_matches('/').to_string();
    let base = if base.contains("://") { base } else { format!("https://{base}") };
    let source = host_of(&base);
    let mut out = SiteSync::new(&base, &source);
    let (attempt, first) = fetch_parsed(f, &base, &source);
    let fatal = attempt.error.as_ref().is_some_and(FetchError::host_unreachable);
    out.reachable = attempt.error.is_none() || !fatal;
    out.attempts.push(attempt);
    if fatal {
        return out;
    }
    let mut scraped = Vec::new();
    let mut candidates: Vec<String> = Vec::new();
    if let Some(p) = first {
        if is_feed(p.format) && !p.papers.is_empty() {
            out.endpoint = Some(base.clone());
            out.format = Some(p.format);
            let next = p.next.clone();
            out.papers = p.papers;
            follow(f, next, &source, opts, &mut out);
            return finish(out, Vec::new(), opts);
        }
        candidates.extend(p.alternates.iter().cloned());
        scraped = p.papers;
    }
    if opts.probe_well_known {
        for path in WELL_KNOWN {
            let u = resolve_url(&base, path);
            if !candidates.contains(&u) {
                candidates.push(u);
            }
        }
    }
    for c in candidates {
        if c == base {
            continue;
        }
        let (attempt, parsed) = fetch_parsed(f, &c, &source);
        let fatal = attempt.error.as_ref().is_some_and(FetchError::host_unreachable);
        out.attempts.push(attempt);
        if fatal {
            break;
        }
        if let Some(p) = parsed
            && is_feed(p.format)
            && !p.papers.is_empty()
        {
            out.endpoint = Some(c.clone());
            out.format = Some(p.format);
            let next = p.next.clone();
            out.papers = p.papers;
            follow(f, next, &source, opts, &mut out);
            break;
        }
    }
    finish(out, scraped, opts)
}

fn follow(f: &dyn Fetcher, mut next: Option<String>, source: &str, opts: &SyncOptions, out: &mut SiteSync) {
    let mut pages = 0;
    let mut seen = std::collections::HashSet::new();
    while let Some(n) = next.take() {
        if pages >= opts.max_pages || out.papers.len() >= opts.max_papers || !seen.insert(n.clone()) {
            break;
        }
        pages += 1;
        let (attempt, parsed) = fetch_parsed(f, &n, source);
        out.attempts.push(attempt);
        let Some(p) = parsed else { break };
        if p.papers.is_empty() {
            break;
        }
        next = p.next;
        out.papers.extend(p.papers);
    }
}

fn finish(mut out: SiteSync, scraped: Vec<Paper>, opts: &SyncOptions) -> SiteSync {
    let mut merged: Vec<Paper> = Vec::new();
    let mut index: BTreeMap<String, usize> = BTreeMap::new();
    for p in out.papers.drain(..).chain(scraped) {
        match index.get(&p.id) {
            Some(&i) => merged[i].absorb(p),
            None => {
                index.insert(p.id.clone(), merged.len());
                merged.push(p);
            }
        }
    }
    merged.truncate(opts.max_papers);
    out.papers = merged;
    out
}

// ---------------------------------------------------------------- enrichment

#[derive(Clone, Debug, Default, Serialize)]
pub struct EnrichReport {
    pub requested: usize,
    pub enriched: usize,
    pub errors: Vec<String>,
}

/// Whether a record lacks metadata a landing page would supply.
pub fn needs_enrichment(p: &Paper) -> bool {
    (p.eprint.is_some() || p.arxiv.is_some())
        && (p.summary.is_empty() || p.authors.is_empty() || looks_placeholder(&p.title))
}

/// Fills in titles, authors and abstracts from the arXiv API (in batches)
/// and from ePrint landing pages, for at most `max` papers.
pub fn enrich(f: &dyn Fetcher, papers: &mut [Paper], max: usize, pause: Duration) -> EnrichReport {
    let mut report = EnrichReport::default();
    let todo: Vec<usize> = (0..papers.len()).filter(|&i| needs_enrichment(&papers[i])).take(max).collect();
    report.requested = todo.len();
    // arXiv: one API call per 50 identifiers.
    let arxiv: Vec<usize> = todo.iter().copied().filter(|&i| papers[i].arxiv.is_some()).collect();
    for chunk in arxiv.chunks(50) {
        let ids: Vec<String> = chunk.iter().filter_map(|&i| papers[i].arxiv.clone()).collect();
        let url = format!("https://export.arxiv.org/api/query?id_list={}&max_results={}", ids.join(","), ids.len());
        match f.get(&url) {
            Ok(r) => {
                let parsed =
                    parse_document(&String::from_utf8_lossy(&r.body), r.content_type.as_deref(), &url, "arxiv.org");
                for q in parsed.papers {
                    if let Some(&i) = chunk.iter().find(|&&i| papers[i].arxiv == q.arxiv) {
                        papers[i].absorb(q);
                        report.enriched += 1;
                    }
                }
            }
            Err(e) => {
                let stop = e.host_unreachable();
                report.errors.push(format!("arXiv API: {e}"));
                if stop {
                    break;
                }
            }
        }
        std::thread::sleep(pause);
    }
    // ePrint: landing pages carry citation metadata.
    let eprint: Vec<usize> = todo.iter().copied().filter(|&i| papers[i].arxiv.is_none()).collect();
    for i in eprint {
        let Some(id) = papers[i].eprint.clone() else { continue };
        let url = normalize::eprint_page(&id);
        match f.get(&url) {
            Ok(r) => {
                let parsed = parse_document(
                    &String::from_utf8_lossy(&r.body),
                    r.content_type.as_deref(),
                    &url,
                    "eprint.iacr.org",
                );
                if let Some(mut q) =
                    parsed.papers.into_iter().find(|q| q.eprint.as_deref() == Some(id.as_str()) || q.eprint.is_none())
                {
                    q.eprint = Some(id.clone());
                    q.id = papers[i].id.clone();
                    papers[i].absorb(q);
                    report.enriched += 1;
                }
            }
            Err(e) => {
                let stop = e.host_unreachable();
                report.errors.push(format!("ePrint {id}: {e}"));
                if stop {
                    break;
                }
            }
        }
        std::thread::sleep(pause);
    }
    report
}

/// A bot-protection page (Cloudflare and similar) served instead of the
/// file: only a person in a browser can get past it, and Kurt does not try.
pub fn is_challenge(body: &[u8]) -> bool {
    let head = String::from_utf8_lossy(&body[..body.len().min(16 << 10)]).to_lowercase();
    head.contains("challenges.cloudflare.com")
        || head.contains("<title>just a moment")
        || head.contains("cf-chl-")
        || head.contains("<title>attention required")
}

/// Downloads a PDF, checking its signature, which may come after something
/// else but not late.
pub fn download_pdf(f: &dyn Fetcher, url: &str) -> Result<Vec<u8>, FetchError> {
    let r = f.get(url)?;
    if !r.body.windows(5).take(1024).any(|w| w == b"%PDF-") {
        if is_challenge(&r.body) {
            return Err(FetchError::Challenged { host: crate::normalize::host_of(&r.url) });
        }
        return Err(FetchError::NotPdf);
    }
    Ok(r.body)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Page(&'static str);

    impl Fetcher for Page {
        fn get(&self, url: &str) -> Result<Fetched, FetchError> {
            Ok(Fetched { url: url.into(), status: 200, content_type: None, body: self.0.as_bytes().to_vec() })
        }
    }

    /// Serves the same slow answer to everyone: its head, then five pieces
    /// with a pause before each, or no more after the first.
    #[cfg(feature = "net")]
    fn slow_server(pause: Duration, stalls: bool) -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for mut s in listener.incoming().flatten() {
                std::thread::spawn(move || {
                    let _ = s.read(&mut [0; 4096]);
                    let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 25\r\nConnection: close\r\n\r\n");
                    for i in 0..5 {
                        std::thread::sleep(if stalls && i > 0 { pause * 20 } else { pause });
                        if s.write_all(b"%PDF-").is_err() {
                            return;
                        }
                    }
                });
            }
        });
        format!("http://{address}/a.pdf")
    }

    #[cfg(feature = "net")]
    #[test]
    fn a_large_file_may_take_its_time() {
        let (pause, patience) = (Duration::from_millis(200), Duration::from_millis(800));
        let url = slow_server(pause, false);
        assert_eq!(download_pdf(&HttpFetcher::new(patience), &url), Err(FetchError::Timeout));
        assert_eq!(download_pdf(&HttpFetcher::for_files(patience), &url).map(|b| b.len()), Ok(25));
        let start = std::time::Instant::now();
        assert_eq!(
            download_pdf(&HttpFetcher::for_files(patience), &slow_server(pause, true)),
            Err(FetchError::Timeout)
        );
        assert!(start.elapsed() < pause * 20, "it gives up when nothing comes");
    }

    #[test]
    fn a_browser_check_is_reported_as_such() {
        let page = Page(
            "<!DOCTYPE html><html><head><title>Just a moment...</title><script src=\"https://challenges.cloudflare.com/x\"></script>",
        );
        let e = download_pdf(&page, "https://eprint.iacr.org/2004/332.pdf").unwrap_err();
        assert_eq!(e, FetchError::Challenged { host: "eprint.iacr.org".into() });
        assert!(e.to_string().contains("browser") && e.a_person_may_get_it());
        assert_eq!(download_pdf(&Page("<html>hello</html>"), "https://x.org/a.pdf"), Err(FetchError::NotPdf));
        assert!(download_pdf(&Page("%PDF-1.5 ..."), "https://x.org/a.pdf").is_ok());
        assert!(download_pdf(&Page("Received: by mail\n\n%PDF-1.5 ..."), "https://x.org/a.pdf").is_ok());
    }
}
