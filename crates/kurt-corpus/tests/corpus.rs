//! Feed formats, endpoint discovery against an offline fetcher, and the
//! corpus built on the knowledge base.

#![allow(clippy::unwrap_used)]

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use kurt_corpus::{
    Corpus, FetchError, Fetched, Fetcher, Format, SearchQuery, SyncOptions, enrich, parse_document, sync_site, topics,
};
use kurt_kb::KnowledgeBase;

fn fixture(name: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
    std::fs::read_to_string(path).unwrap()
}

/// Serves fixtures by URL and records what was requested.
struct Mock {
    pages: HashMap<String, (String, String)>,
    unreachable: bool,
    log: Mutex<Vec<String>>,
}

impl Mock {
    fn new(pages: &[(&str, &str, &str)]) -> Mock {
        Mock {
            pages: pages.iter().map(|(u, ct, f)| (u.to_string(), (ct.to_string(), fixture(f)))).collect(),
            unreachable: false,
            log: Mutex::new(Vec::new()),
        }
    }
}

impl Fetcher for Mock {
    fn get(&self, url: &str) -> Result<Fetched, FetchError> {
        self.log.lock().unwrap().push(url.to_string());
        if self.unreachable {
            return Err(FetchError::HostNotFound { host: kurt_corpus::normalize::host_of(url) });
        }
        match self.pages.get(url) {
            Some((ct, body)) => Ok(Fetched {
                url: url.to_string(),
                status: 200,
                content_type: Some(ct.clone()),
                body: body.clone().into_bytes(),
            }),
            None => Err(FetchError::Status { status: 404 }),
        }
    }
}

#[test]
fn rss_feed() {
    let p = parse_document(
        &fixture("eprint_rss.xml"),
        Some("application/rss+xml"),
        "https://feed.example.org/rss.xml",
        "feed.example.org",
    );
    assert_eq!(p.format, Format::Rss);
    assert_eq!(p.next.as_deref(), Some("https://feed.example.org/rss.xml?page=2"));
    assert_eq!(p.papers.len(), 2);
    let nova = &p.papers[0];
    assert_eq!(nova.id, "eprint:2021/370");
    assert_eq!(nova.authors, vec!["Abhiram Kothapalli", "Srinath Setty", "Ioanna Tzialla"]);
    assert_eq!(nova.date.as_deref(), Some("2021-03-26"));
    assert_eq!(nova.pdf_url.as_deref(), Some("https://eprint.iacr.org/2021/370.pdf"));
    assert!(nova.summary.contains("relaxed R1CS, giving"), "{}", nova.summary);
    let marlin = &p.papers[1];
    assert_eq!(marlin.title, "Marlin: Preprocessing zkSNARKs with Universal and Updatable SRS");
    assert_eq!(marlin.authors.len(), 3);
    assert!(marlin.summary.starts_with("Fixture abstract: a preprocessing zkSNARK"), "{}", marlin.summary);
    assert_eq!(marlin.tags, vec!["Cryptographic protocols", "zkSNARKs"]);
    assert_eq!(marlin.date.as_deref(), Some("2019-09-19"));
}

#[test]
fn atom_feed_from_arxiv() {
    let p = parse_document(&fixture("arxiv_atom.xml"), None, "https://export.arxiv.org/api/query", "arxiv.org");
    assert_eq!(p.format, Format::Atom);
    assert_eq!(p.papers.len(), 2);
    let mip = &p.papers[0];
    assert_eq!(mip.id, "arxiv:2001.04383");
    assert_eq!(mip.title, "MIP* = RE");
    assert_eq!(mip.authors.len(), 5);
    assert_eq!(mip.date.as_deref(), Some("2020-01-13"));
    assert_eq!(mip.pdf_url.as_deref(), Some("http://arxiv.org/pdf/2001.04383v3"));
    assert!(mip.tags.contains(&"cs.CC".to_string()));
    assert_eq!(p.papers[1].arxiv.as_deref(), Some("2402.06093"));
}

#[test]
fn json_feed_and_generic_api() {
    let p = parse_document(&fixture("jsonfeed.json"), None, "https://feed.example.org/feed.json", "feed.example.org");
    assert_eq!(p.format, Format::JsonFeed);
    assert_eq!(p.papers.len(), 2);
    assert_eq!(p.papers[0].id, "eprint:2016/260");
    assert_eq!(p.papers[0].authors, vec!["Jens Groth"]);
    assert_eq!(p.papers[1].id, "eprint:2019/953");
    assert_eq!(p.papers[1].pdf_url.as_deref(), Some("https://eprint.iacr.org/2019/953.pdf"));

    let a = parse_document(
        &fixture("api_page1.json"),
        Some("application/json"),
        "https://feed.example.org/api/papers",
        "feed.example.org",
    );
    assert_eq!(a.format, Format::Json);
    assert_eq!(a.next.as_deref(), Some("https://feed.example.org/api/papers?page=2"));
    let stir = &a.papers[0];
    assert_eq!(stir.id, "eprint:2024/390");
    assert_eq!(stir.authors, vec!["Gal Arnon", "Alessandro Chiesa", "Giacomo Fenzi", "Eylon Yogev"]);
    assert_eq!(stir.tags, vec!["proximity testing", "IOP"]);
    let b = parse_document(
        &fixture("api_page2.json"),
        None,
        "https://feed.example.org/api/papers?page=2",
        "feed.example.org",
    );
    assert_eq!(b.papers[0].id, "eprint:2024/1586");
    assert_eq!(b.papers[0].authors.len(), 4);
    assert_eq!(b.next, None);
}

#[test]
fn html_listing() {
    let p =
        parse_document(&fixture("listing.html"), Some("text/html"), "https://news.example.org/", "news.example.org");
    assert_eq!(p.format, Format::Html);
    assert_eq!(p.alternates, vec!["https://news.example.org/rss.xml"]);
    assert_eq!(p.next.as_deref(), Some("https://news.example.org/page/2"));
    let ids: Vec<&str> = p.papers.iter().map(|x| x.id.as_str()).collect();
    assert_eq!(
        ids,
        vec!["eprint:2023/573", "eprint:2024/257", "arxiv:2001.04383", "eprint:2016/116"],
        "{:#?}",
        p.papers
    );
    let hyper = &p.papers[0];
    assert_eq!(hyper.title, "HyperNova: Recursive Arguments for Customizable Constraint Systems");
    assert_eq!(hyper.authors, vec!["Abhiram Kothapalli", "Srinath Setty"]);
    assert!(hyper.summary.contains("customizable constraint systems"));
    assert_eq!(hyper.date.as_deref(), Some("2023-04-20"));
    let lf = &p.papers[1];
    assert_eq!(lf.title, "LatticeFold: A Lattice-based Folding Scheme and its Applications to Succinct Proof Systems");
    assert_eq!(lf.authors, vec!["Dan Boneh", "Binyi Chen"]);
    assert_eq!(p.papers[2].title, "MIP* = RE");
    // Only a bare link: a placeholder title until enrichment.
    assert_eq!(p.papers[3].title, "ePrint 2016/116");
}

#[test]
fn discovers_advertised_feeds_and_follows_pages() {
    let f = Mock::new(&[
        ("https://news.example.org", "text/html", "listing.html"),
        ("https://news.example.org/rss.xml", "application/rss+xml", "eprint_rss.xml"),
    ]);
    let s = sync_site(&f, "news.example.org/", &SyncOptions::default());
    assert!(s.reachable);
    assert_eq!(s.endpoint.as_deref(), Some("https://news.example.org/rss.xml"));
    assert_eq!(s.format, Some(Format::Rss));
    // Feed papers plus the papers linked from the page.
    let ids: Vec<&str> = s.papers.iter().map(|p| p.id.as_str()).collect();
    assert!(ids.contains(&"eprint:2021/370") && ids.contains(&"eprint:2023/573"), "{ids:?}");
    // The feed's next page (not served) was tried once.
    assert!(f.log.lock().unwrap().iter().any(|u| u == "https://feed.example.org/rss.xml?page=2"));

    let api = Mock::new(&[
        ("https://api.example.org", "text/html", "eprint_landing.html"),
        ("https://api.example.org/api/papers", "application/json", "api_page1.json"),
        ("https://api.example.org/api/papers?page=2", "application/json", "api_page2.json"),
    ]);
    let s = sync_site(&api, "https://api.example.org", &SyncOptions::default());
    assert_eq!(s.endpoint.as_deref(), Some("https://api.example.org/api/papers"));
    let ids: Vec<&str> = s.papers.iter().map(|p| p.id.as_str()).collect();
    assert!(ids.contains(&"eprint:2024/390") && ids.contains(&"eprint:2024/1586"), "{ids:?}");
}

#[test]
fn unreachable_site_is_reported_once() {
    let mut f = Mock::new(&[]);
    f.unreachable = true;
    let s = sync_site(&f, kurt_corpus::SNARK_EXPRESS, &SyncOptions::default());
    assert!(!s.reachable);
    assert!(s.papers.is_empty());
    assert_eq!(f.log.lock().unwrap().len(), 1, "no point probing other paths of an unresolvable host");
    assert!(s.summary().contains("network policy"), "{}", s.summary());
}

#[test]
fn enriches_placeholders_from_landing_pages() {
    let f = Mock::new(&[("https://eprint.iacr.org/2016/116", "text/html", "eprint_landing.html")]);
    let mut papers =
        parse_document(&fixture("listing.html"), None, "https://news.example.org/", "news.example.org").papers;
    let r = enrich(&f, &mut papers, 10, Duration::ZERO);
    let iop = papers.iter().find(|p| p.id == "eprint:2016/116").unwrap();
    assert_eq!(iop.title, "Interactive Oracle Proofs");
    assert_eq!(iop.authors, vec!["Eli Ben-Sasson", "Alessandro Chiesa", "Nicholas Spooner"]);
    assert_eq!(iop.date.as_deref(), Some("2016-02-12"));
    assert!(r.enriched >= 1, "{r:?}");
}

#[test]
fn corpus_on_the_knowledge_base() {
    let kb = KnowledgeBase::load().unwrap();
    let mut c = Corpus::seed(&kb);
    assert_eq!(c.len(), kb.refs().len());
    let nova = c.get("eprint:2021/370").unwrap();
    assert_eq!(nova.kb_ref.as_deref(), Some("KST22"));
    assert!(nova.topics.iter().any(|t| t == "nova" || t == "folding_scheme"), "{:?}", nova.topics);
    assert!(nova.areas.iter().any(|a| a == "proofs"), "{:?}", nova.areas);

    // A feed record of a seed paper fills in its abstract.
    let feed = parse_document(&fixture("eprint_rss.xml"), None, "https://feed.example.org/rss.xml", "feed.example.org");
    let stats = c.merge(feed.papers);
    c.annotate(&kb);
    assert_eq!(stats.added, 0, "both papers are in the bibliography");
    assert_eq!(stats.updated, 2);
    let nova = c.get("eprint:2021/370").unwrap();
    assert!(nova.summary.starts_with("Fixture abstract"));
    assert_eq!(nova.sources, vec!["kb", "feed.example.org"]);

    // Plain search, and concept-aware search: "IOP" finds "Interactive
    // Oracle Proofs" through the knowledge base.
    let r = c.search(Some(&kb), &SearchQuery { q: "folding schemes".into(), ..SearchQuery::default() });
    assert!(
        r.hits.iter().take(3).any(|h| h.paper.id == "eprint:2021/370"),
        "{:#?}",
        r.hits.iter().map(|h| &h.paper.title).collect::<Vec<_>>()
    );
    let r = c.search(Some(&kb), &SearchQuery { q: "IOP".into(), ..SearchQuery::default() });
    assert!(r.concepts.contains(&"iop".to_string()));
    assert!(r.hits.iter().take(5).any(|h| h.paper.kb_ref.as_deref() == Some("BCS16")));
    // Filters.
    let r = c.search(
        Some(&kb),
        &SearchQuery { area: Some("complexity".into()), year_to: Some(1990), ..SearchQuery::default() },
    );
    assert!(r.total > 0 && r.hits.iter().all(|h| h.paper.year().unwrap() <= 1990));

    let rel = c.related("eprint:2021/370", 5);
    assert!(
        rel.iter()
            .any(|h| ["KS22", "KS23", "KS23b", "BC23", "BC24"].contains(&h.paper.kb_ref.as_deref().unwrap_or(""))),
        "{:#?}",
        rel.iter().map(|h| &h.paper.title).collect::<Vec<_>>()
    );

    let st = c.stats(&kb);
    assert_eq!(st.papers, c.len());
    assert!(st.areas.iter().any(|a| a.id == "proofs"));

    let tr = c.topic_report(&kb, "folding_scheme", 10).unwrap();
    assert!(tr.total >= 3, "{tr:#?}");

    let facts = topics::facts_citing(&kb, "Gro16");
    assert!(!facts.is_empty());

    // Round trip through the cache file.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("corpus.json");
    c.save(&path).unwrap();
    let d = Corpus::open(&path, &kb).unwrap();
    assert_eq!(d.len(), c.len());
    assert!(d.get("eprint:2021/370").unwrap().summary.starts_with("Fixture abstract"));
}

/// SNARK Express: the API origin comes from the page's CSP, the list is
/// paged, and relations are fetched for flagged papers.
#[test]
fn snark_express_api() {
    let page = r#"<!doctype html><html><head><meta http-equiv="Content-Security-Policy" content="default-src 'self'; connect-src 'self' https://api.snark.example https://tex.example.net"></head><body><div id="root"></div></body></html>"#;
    let row = |id: u64, title: &str, url: &str, incoming: &[&str]| {
        serde_json::json!({
            "id": id, "title": title, "url": url,
            "abstract": "Fixture abstract about folding schemes.",
            "authors": "Abhiram Kothapalli, Srinath Setty",
            "published_date": "2023-04-20", "conference": "CRYPTO 2024",
            "created_at": "2024-05-01T10:00:00Z", "tags": ["folding", "snark"],
            "vote_count": 7, "incoming_relations": incoming
        })
    };
    let p1 = serde_json::json!({
        "papers": [row(12, "HyperNova: Recursive Arguments for Customizable Constraint Systems", "https://eprint.iacr.org/2023/573", &["breaks"])],
        "pagination": { "total": 2, "limit": 1, "offset": 0, "hasMore": true }
    });
    let p2 = serde_json::json!({
        "papers": [row(9, "An attack on a folding scheme (fixture)", "https://example.org/attack.pdf", &[])],
        "pagination": { "total": 2, "limit": 200, "offset": 1, "hasMore": false }
    });
    let rels = serde_json::json!({ "relations": [{
        "id": 1, "source_id": 9, "kind": "breaks", "target_id": 12, "evidence": "https://example.org/attack.pdf",
        "note": null, "direction": "in",
        "other": { "id": 9, "title": "An attack on a folding scheme (fixture)", "url": "https://example.org/attack.pdf" }
    }]});
    let probe =
        serde_json::json!({ "papers": [], "pagination": { "total": 2, "limit": 1, "offset": 0, "hasMore": true } });
    let mut f = Mock::new(&[]);
    let mut put = |u: &str, ct: &str, body: String| {
        f.pages.insert(u.to_string(), (ct.to_string(), body));
    };
    put("https://news.snark.express", "text/html", page.to_string());
    put("https://api.snark.example/api/papers?sort=new&limit=1", "application/json", probe.to_string());
    put("https://api.snark.example/api/papers?sort=new&limit=200&offset=0", "application/json", p1.to_string());
    put("https://api.snark.example/api/papers?sort=new&limit=200&offset=1", "application/json", p2.to_string());
    put("https://api.snark.example/api/relations?paper=12", "application/json", rels.to_string());
    let s = kurt_corpus::snarkexpress::sync(&f, "https://news.snark.express/", None, &SyncOptions::default());
    assert!(s.reachable);
    assert_eq!(s.endpoint.as_deref(), Some("https://api.snark.example/api/papers"));
    assert_eq!(s.papers.len(), 2);
    let hyper = s.papers.iter().find(|p| p.snark_express_id == Some(12)).unwrap();
    assert_eq!(hyper.id, "eprint:2023/573");
    assert_eq!(hyper.votes, Some(7));
    assert_eq!(hyper.venue.as_deref(), Some("CRYPTO 2024"));
    assert_eq!(hyper.relations[0].describe(), "broken by An attack on a folding scheme (fixture)");
    let attack = s.papers.iter().find(|p| p.snark_express_id == Some(9)).unwrap();
    assert_eq!(attack.relations[0].kind, "breaks");
    assert_eq!(attack.relations[0].direction, "out");

    // Merged into the corpus, the SNARK Express record lands on the seed
    // paper with the same ePrint id.
    let kb = KnowledgeBase::load().unwrap();
    let mut c = Corpus::seed(&kb);
    c.merge(s.papers);
    let merged = c.get("eprint:2023/573").unwrap();
    assert_eq!(merged.kb_ref.as_deref(), Some("KS23"));
    assert_eq!(merged.snark_express_id, Some(12));
}
