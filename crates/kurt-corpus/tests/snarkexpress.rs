//! The connector to SNARK Express, against a stand-in for its API.

#![allow(clippy::unwrap_used)]

#[path = "support/site.rs"]
mod site;

use std::sync::Mutex;
use std::time::Duration;

use kurt_corpus::snarkexpress::{self, API};
use kurt_corpus::{
    Corpus, FetchError, Fetched, Fetcher, SNARK_EXPRESS, SearchQuery, Show, SiteSync, Sort, Standing, SyncOptions,
    bibtex,
};
use kurt_kb::KnowledgeBase;
use serde_json::json;
use site::Site;

/// Serves a [`Site`] at an origin, and a page at the site's address.
struct Net {
    site: Site,
    origin: String,
    page: Option<String>,
    /// How many requests to refuse with "too many requests" first.
    busy: Mutex<usize>,
    log: Mutex<Vec<String>>,
}

impl Net {
    fn new(site: Site) -> Net {
        Net { site, origin: API.into(), page: None, busy: Mutex::new(0), log: Mutex::new(Vec::new()) }
    }

    fn requests(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }
}

impl Fetcher for Net {
    fn get(&self, url: &str) -> Result<Fetched, FetchError> {
        self.log.lock().unwrap().push(url.to_string());
        let reply = |ct: &str, body: String| {
            Ok(Fetched { url: url.into(), status: 200, content_type: Some(ct.into()), body: body.into_bytes() })
        };
        if let Some(target) = url.strip_prefix(&self.origin) {
            let mut busy = self.busy.lock().unwrap();
            if *busy > 0 {
                *busy -= 1;
                return Err(FetchError::RateLimited { host: "api".into(), seconds: 30 });
            }
            return match self.site.answer(target) {
                (200, v) => reply("application/json", v.to_string()),
                (status, _) => Err(FetchError::Status { status }),
            };
        }
        match &self.page {
            Some(p) if url.trim_end_matches('/') == SNARK_EXPRESS => reply("text/html", p.clone()),
            Some(_) => Err(FetchError::Status { status: 404 }),
            None => Err(FetchError::HostNotFound { host: kurt_corpus::normalize::host_of(url) }),
        }
    }
}

fn quick() -> SyncOptions {
    SyncOptions { pace: Duration::ZERO, ..SyncOptions::default() }
}

fn fetch(net: &Net) -> SiteSync {
    snarkexpress::sync(net, SNARK_EXPRESS, None, &quick())
}

fn kb() -> &'static KnowledgeBase {
    static KB: std::sync::OnceLock<KnowledgeBase> = std::sync::OnceLock::new();
    KB.get_or_init(|| KnowledgeBase::load().unwrap())
}

#[test]
fn the_whole_database_in_a_few_requests() {
    let net = Net::new(Site::demo());
    let s = fetch(&net);
    assert!(s.reachable && s.complete && s.relations_complete && s.curated, "{s:?}");
    assert!(s.warnings.is_empty() && s.problem().is_none(), "{:?}", s.warnings);
    assert_eq!((s.papers.len(), s.total), (6, Some(6)));
    assert_eq!(
        net.requests(),
        [
            "/api/papers?sort=new&limit=1000&offset=0",
            "/api/relations/history?limit=200&offset=0",
            "/api/papers/tags",
            "/api/open-problems?limit=200",
        ]
        .map(|r| format!("{API}{r}"))
    );
    let by = |id: u64| s.papers.iter().find(|p| p.snark_express_id == Some(id)).unwrap();
    assert_eq!(by(12).venue.as_deref(), Some("CRYPTO 2024"));
    assert!(by(12).relations.is_empty(), "a relation that was taken back does not count");
    assert_eq!(by(20).relations[0].describe(), "broken by Breaking an invented hash-based argument");
    assert_eq!(by(20).relations[0].by.as_deref(), Some("ada"));
    assert_eq!(by(21).relations.iter().filter(|r| r.direction == "out").count(), 2);
    assert_eq!(by(20).summary, "Fixture abstract: a construction, and a proof.\n\nIt holds for $a < b$ and $c > d$.");
    assert_eq!(s.concerns.as_ref().unwrap().len(), 1, "an answered question is closed");
    assert_eq!(s.tags.as_ref().unwrap().len(), 8);
}

#[test]
fn long_lists_come_in_pages() {
    let mut site = Site::default();
    for i in 0..2300u64 {
        let date = format!("20{:02}-01-01", i % 25);
        site.papers.push(site::paper(
            i + 1,
            &format!("Paper {i}"),
            &format!("https://example.org/{i}"),
            &date,
            None,
            &[],
        ));
    }
    let net = Net::new(site);
    let s = fetch(&net);
    assert!(s.complete);
    assert_eq!(s.papers.len(), 2300);
    assert_eq!(net.requests().iter().filter(|u| u.contains("/api/papers?")).count(), 3);
}

/// What did not arrive is said, and is no reason to forget what is known.
#[test]
fn a_list_that_breaks_off_is_not_the_whole_list() {
    let mut site = Site::default();
    for i in 0..1500u64 {
        site.papers.push(site::paper(
            i + 1,
            &format!("Paper {i}"),
            &format!("https://example.org/{i}"),
            "2024",
            None,
            &[],
        ));
    }
    let mut c = Corpus::seed(kb());
    let seeds = c.len();
    c.apply(kb(), &fetch(&Net::new(site.clone())));
    assert_eq!(c.len(), seeds + 1500);
    assert!(!c.due(SNARK_EXPRESS, Duration::from_secs(3600)));

    site.failing.push(("/api/papers?sort=new&limit=1000&offset=1000".into(), 500));
    let s = fetch(&Net::new(site));
    assert!(!s.complete);
    assert!(s.problem().unwrap().contains("broke off after 1000 of 1500 papers"), "{:?}", s.problem());
    let m = c.apply(kb(), &s);
    assert_eq!(m.removed, 0);
    assert_eq!(c.len(), seeds + 1500);
    assert!(c.syncs.last().unwrap().error.is_some());

    // A database that was emptied, for a moment or by accident.
    let s = fetch(&Net::new(Site::default()));
    assert_eq!((s.reachable, s.complete, s.problem().is_some()), (true, false, true));
    assert_eq!(c.apply(kb(), &s).removed, 0);
    assert_eq!(c.len(), seeds + 1500);
}

#[test]
fn waits_when_it_is_told_to() {
    let net = Net { busy: Mutex::new(2), ..Net::new(Site::demo()) };
    assert!(fetch(&net).complete, "two refusals, then the answer");
    let net = Net { busy: Mutex::new(100), page: Some("<html></html>".into()), ..Net::new(Site::demo()) };
    let s = fetch(&net);
    assert!(s.papers.is_empty());
    assert!(s.attempts[0].error.as_ref().unwrap().to_string().contains("try again in 30 seconds"));
}

/// The page of the site names the API's origin, should it move.
#[test]
fn finds_the_api_when_it_moves() {
    let page = r#"<!doctype html><html><head><meta http-equiv="Content-Security-Policy" content="default-src 'self'; connect-src 'self' https://api.snark.example https://tex.example.net"></head><body></body></html>"#;
    let net = Net { origin: "https://api.snark.example".into(), page: Some(page.into()), ..Net::new(Site::demo()) };
    let s = fetch(&net);
    assert!(s.complete);
    assert_eq!(s.endpoint.as_deref(), Some("https://api.snark.example/api/papers"));
    assert_eq!(s.base, SNARK_EXPRESS);

    // Told where it is, Kurt asks there and nowhere else.
    let net = Net { origin: "http://localhost:3001".into(), ..Net::new(Site::demo()) };
    let s = snarkexpress::sync(&net, SNARK_EXPRESS, Some("http://localhost:3001/api/"), &quick());
    assert!(s.complete);
    assert!(net.requests().iter().all(|u| u.starts_with("http://localhost:3001/api/")));
    // The API's own address is as good as the site's.
    let net = Net::new(Site::demo());
    let s = snarkexpress::sync(&net, "https://snarkexpress.up.railway.app/api", None, &quick());
    assert!(s.complete);
    assert_eq!((s.base.as_str(), s.source.as_str()), (SNARK_EXPRESS, "news.snark.express"));
}

#[test]
fn an_unreachable_site_is_not_probed() {
    let net = Net { origin: "https://nowhere.example".into(), ..Net::new(Site::demo()) };
    let s = fetch(&net);
    assert!(!s.reachable && s.papers.is_empty());
    assert_eq!(net.requests().len(), 2, "the API and the site, once each");
    let mut c = Corpus::seed(kb());
    let n = c.len();
    c.apply(kb(), &s);
    assert_eq!(c.len(), n);
    assert!(c.syncs[0].error.as_ref().unwrap().contains("could not be resolved"), "{:?}", c.syncs[0].error);
    // Not again right away, but not only tomorrow either.
    assert!(!c.due(SNARK_EXPRESS, Duration::from_secs(6 * 3600)));
    assert!(c.due(SNARK_EXPRESS, Duration::ZERO));
}

/// The corpus follows the database: what is withdrawn, renamed or deleted
/// there does not linger here, and what others know about a paper stays.
#[test]
fn the_corpus_follows_the_database() {
    let mut site = Site::demo();
    let mut c = Corpus::seed(kb());
    let seeds = c.len();
    let m = c.apply(kb(), &fetch(&Net::new(site.clone())));
    assert_eq!((m.added, m.removed), (5, 0), "one of the six is in the bibliography");
    let hyper = c.get("eprint:2023/573").unwrap();
    assert_eq!(hyper.kb_ref.as_deref(), Some("KS23"));
    assert_eq!((hyper.snark_express_id, hyper.votes, hyper.comments), (Some(12), Some(7), Some(2)));
    assert_eq!(hyper.standing, None);
    assert_eq!(c.get("eprint:2024/9001").unwrap().standing, Some(Standing::Broken));
    assert_eq!(c.get("eprint:2023/9004").unwrap().standing, Some(Standing::Repaired));
    let attack = c.get("eprint:2025/9002").unwrap();
    assert_eq!(attack.standing, None);
    assert_eq!(attack.relations[0].other_id.as_deref(), Some("eprint:2024/9001"));

    // Nothing changed: nothing to report.
    let m = c.apply(kb(), &fetch(&Net::new(site.clone())));
    assert_eq!((m.added, m.updated, m.removed), (0, 0, 0));

    site.edit("revoke", 1, 21, "breaks", 20, None);
    site.row(23)["title"] = json!("An invented lattice commitment, revised");
    site.row(24)["url"] = json!("https://eprint.iacr.org/2022/9005");
    site.delete(22);
    site.delete(12);
    let m = c.apply(kb(), &fetch(&Net::new(site)));
    assert_eq!(m.removed, 1, "deleted there, and known from nowhere else");
    assert_eq!(c.len(), seeds + 4);
    assert_eq!(c.get("eprint:2024/9001").unwrap().standing, None);
    let commitment = c.get("eprint:2023/9004").unwrap();
    assert_eq!(commitment.title, "An invented lattice commitment, revised");
    assert_eq!(commitment.standing, Some(Standing::Broken), "the paper that fixed it is gone");
    let note = c.papers.iter().find(|p| p.snark_express_id == Some(24)).unwrap();
    assert_eq!(note.id, "eprint:2022/9005", "it got a link of its own");
    let hyper = c.get("eprint:2023/573").unwrap();
    assert_eq!((hyper.sources.len(), hyper.snark_express_id, hyper.votes), (1, None, None));
}

/// Relations that could not be read again are kept as they were.
#[test]
fn unread_relations_are_kept() {
    let mut site = Site::demo();
    let mut c = Corpus::seed(kb());
    c.apply(kb(), &fetch(&Net::new(site.clone())));
    site.failing.push(("/api/relations".into(), 500));
    let s = fetch(&Net::new(site));
    assert!(s.complete && !s.relations_complete);
    c.apply(kb(), &s);
    let broken = c.get("eprint:2024/9001").unwrap();
    assert_eq!(broken.relations.len(), 1);
    assert_eq!(broken.standing, Some(Standing::Broken));
    // Without the history, the papers that carry a mark are asked about.
    let mut site = Site::demo();
    site.failing.push(("/api/relations/history".into(), 500));
    let s = fetch(&Net::new(site));
    assert!(s.relations_complete);
    let by = |id: u64| s.papers.iter().find(|p| p.snark_express_id == Some(id)).unwrap();
    assert_eq!(by(20).relations.len(), 1);
    assert_eq!(by(23).relations.len(), 2);
}

#[test]
fn looking_through_the_corpus() {
    let mut c = Corpus::seed(kb());
    c.apply(kb(), &fetch(&Net::new(Site::demo())));
    let ids = |q: &SearchQuery| -> Vec<u64> {
        c.search(Some(kb()), q).hits.iter().filter_map(|h| h.paper.snark_express_id).collect()
    };
    let q = |f: &dyn Fn(&mut SearchQuery)| {
        let mut q = SearchQuery::default();
        f(&mut q);
        q
    };
    // A tag stands for everything below it, under any of its names.
    assert_eq!(ids(&q(&|q| q.tag = Some("lattice".into()))), [22, 23]);
    assert_eq!(ids(&q(&|q| q.tag = Some("Proof system".into()))), [20, 12]);
    assert_eq!(ids(&q(&|q| q.tag = Some("accumulation".into()))), [12]);
    // A venue, or all of its years.
    let of = |v: &str| {
        let v = v.to_string();
        let all = c.search(Some(kb()), &SearchQuery { venue: Some(v), limit: Some(500), ..SearchQuery::default() });
        all.hits.iter().filter_map(|h| h.paper.snark_express_id).collect::<Vec<_>>()
    };
    assert_eq!(of("crypto 2025"), [20, 23]);
    assert_eq!(of("EUROCRYPT 2026"), [22]);
    assert_eq!(of("CRYPTO"), [20, 12, 23]);
    assert_eq!(ids(&q(&|q| q.show = Some(Show::Broken))), [20]);
    assert_eq!(ids(&q(&|q| q.show = Some(Show::Questioned))), [20]);
    assert_eq!(ids(&q(&|q| q.sort = Sort::Active)), [12, 20]);
    assert_eq!(ids(&q(&|q| (q.sort, q.limit) = (Sort::Top, Some(1)))), [12]);
    assert_eq!(ids(&q(&|q| (q.sort, q.limit) = (Sort::Added, Some(2)))).len(), 2);

    // Facets say what a choice would leave, given the other filters.
    let r = c.search(Some(kb()), &q(&|q| (q.tag, q.facets) = (Some("lattice".into()), true)));
    let f = r.facets.unwrap();
    let count = |name: &str| f.tags.iter().find(|t| t.name == name).map(|t| t.count);
    assert_eq!((count("lattice"), count("snark"), count("ajtai commitment")), (Some(2), Some(2), Some(2)));
    let venues: Vec<(&str, usize)> = f.venues.iter().map(|v| (v.name.as_str(), v.count)).collect();
    assert_eq!(venues, [("EUROCRYPT 2026", 1), ("CRYPTO 2025", 1)]);
    assert_eq!(f.show.iter().find(|s| s.id == "repaired").map(|s| s.count), Some(1));

    // A link, a number or an id names one paper.
    for name in [
        "https://eprint.iacr.org/2023/573",
        "https://eprint.iacr.org/2023/573.pdf",
        "eprint 2023/573",
        "2023/573",
        "https://news.snark.express/paper/12",
        "se:12",
        "#12",
        "eprint:2023/573",
        "kb:KS23",
    ] {
        assert_eq!(c.resolve(name).and_then(|p| p.snark_express_id), Some(12), "{name}");
        assert_eq!(c.search(Some(kb()), &q(&|q| q.q = name.into())).total, 1, "{name}");
    }
    for words in ["", "2023", "hash-based argument", "a", "https://example.org/other"] {
        assert!(c.resolve(words).is_none(), "{words}");
    }

    let open = c.open_problems(None);
    assert_eq!(open.broken.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["eprint:2024/9001"]);
    assert_eq!(open.concerns[0].concern.anchor.as_deref(), Some("§3.1"));
    assert_eq!(c.open_problems(Some("lattice")).broken.len(), 0);

    // The works in a bibliography, by title or by ePrint number.
    let cited = c.cited(&[
        "Ada Example. A Hash-Based Argument with an Invented Weakness. Preprint, 2024.",
        "Cryptology ePrint Archive, Paper 2023/573, 2023.",
        "Nobody. A paper that is not here.",
    ]);
    let ids: Vec<Option<&str>> = cited.iter().map(|p| p.map(|p| p.id.as_str())).collect();
    assert_eq!(ids, [Some("eprint:2024/9001"), Some("eprint:2023/573"), None]);
    assert!(cited[0].unwrap().reported()[0].starts_with("broken by "));

    // Linked papers are not repeated among the related ones.
    let related = c.related("eprint:2023/9004", 5);
    assert!(related.iter().all(|h| h.paper.id != "eprint:2025/9003" && h.paper.id != "eprint:2025/9002"));

    let hyper = c.get("se:12").unwrap();
    assert_eq!(bibtex::suggest_key(hyper, |_| false), "KS23");
    assert!(bibtex::entry(hyper, "KS23").starts_with("@misc{KS23,\n      author = {Abhiram Kothapalli"));
}

#[test]
fn reads_the_discussion_of_a_paper() {
    let net = Net::new(Site::demo());
    let c = snarkexpress::discussion(&net, None, 12).unwrap();
    assert_eq!((c.len(), c[0].by.as_str(), c[0].anchor.as_deref()), (1, "blaise", Some("Lemma 4.2")));
    assert_eq!(c[0].replies[0].text, "In the last hop.");
    assert_eq!(snarkexpress::discussion(&net, None, 999), Err(FetchError::Status { status: 404 }));
}
