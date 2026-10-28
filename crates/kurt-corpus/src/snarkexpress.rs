//! The SNARK Express connector.
//!
//! SNARK Express (news.snark.express) is a community aggregator of
//! cryptography papers. Its JSON API is served from a separate origin,
//! which the site's own page names in the `connect-src` directive of its
//! Content-Security-Policy. Kurt finds the API there (or uses the one it is
//! given), pages through `GET /api/papers?sort=new`, and fetches the typed
//! relations (`breaks`, `fixes`, `improves`, `implements`, `supersedes`) of
//! every paper that has any. When the API cannot be found it falls back to
//! the generic feed discovery, which picks up the RSS feeds under
//! `/api/feeds/`.

use std::time::Duration;

use serde_json::Value;

use crate::fetch::{Attempt, FetchError, Fetcher, SiteSync, SyncOptions, sync_site};
use crate::normalize::{self, host_of, resolve_url};
use crate::paper::{Paper, Relation};
use crate::parse::Format;

/// Hosts served by SNARK Express.
pub fn is_snark_express(url: &str) -> bool {
    let h = host_of(if url.contains("://") { url.to_string() } else { format!("https://{url}") }.as_str());
    h == "news.snark.express" || h == "snark.express" || h.ends_with(".snark.express")
}

/// Papers per list request (the API allows up to 1000).
const PAGE: usize = 200;
/// The API allows 100 requests a minute per client; stay well below.
const PAUSE: Duration = Duration::from_millis(700);

fn get_json(f: &dyn Fetcher, url: &str, attempts: &mut Vec<Attempt>) -> Result<Value, FetchError> {
    match f.get(url) {
        Ok(r) => {
            let v: Value =
                serde_json::from_slice(&r.body).map_err(|e| FetchError::Other { detail: format!("not JSON: {e}") })?;
            attempts.push(Attempt {
                url: url.to_string(),
                format: Some(Format::Json),
                papers: v["papers"].as_array().map_or(0, Vec::len),
                error: None,
            });
            Ok(v)
        }
        Err(e) => {
            attempts.push(Attempt { url: url.to_string(), format: None, papers: 0, error: Some(e.clone()) });
            Err(e)
        }
    }
}

/// Origins named in a page's CSP `connect-src` (other than `'self'`).
pub fn csp_connect_origins(html: &str) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    let Some(i) = lower.find("connect-src") else { return Vec::new() };
    let rest = &html[i + "connect-src".len()..];
    // The directive ends at `;`, or at the end of the attribute.
    let end = rest.find([';', '"']).unwrap_or(rest.len());
    let directive = &rest[..end];
    directive
        .split_whitespace()
        .filter(|t| t.starts_with("https://") || t.starts_with("http://"))
        .map(|t| normalize::decode_entities(t).trim_end_matches('/').to_string())
        .collect()
}

/// Finds the API origin: `explicit` if given, else the CSP of the site's
/// page, else the site itself. Each candidate is checked with a one-paper
/// request.
pub fn discover_api(
    f: &dyn Fetcher,
    site: &str,
    explicit: Option<&str>,
    attempts: &mut Vec<Attempt>,
) -> Result<String, FetchError> {
    let mut candidates: Vec<String> = Vec::new();
    if let Some(e) = explicit {
        candidates.push(e.trim_end_matches('/').trim_end_matches("/api").to_string());
    } else {
        match f.get(site) {
            Ok(r) => {
                attempts.push(Attempt { url: site.to_string(), format: Some(Format::Html), papers: 0, error: None });
                candidates.extend(csp_connect_origins(&String::from_utf8_lossy(&r.body)));
            }
            Err(e) => {
                attempts.push(Attempt { url: site.to_string(), format: None, papers: 0, error: Some(e.clone()) });
                if e.host_unreachable() {
                    return Err(e);
                }
            }
        }
        candidates.push(site.trim_end_matches('/').to_string());
    }
    let mut last = FetchError::Other { detail: "no SNARK Express API found".into() };
    for c in candidates {
        let probe = format!("{c}/api/papers?sort=new&limit=1");
        match get_json(f, &probe, attempts) {
            Ok(v) if v["papers"].is_array() && v["pagination"].is_object() => return Ok(c),
            Ok(_) => {}
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// One row of `GET /api/papers` as a paper record.
pub fn paper_from_row(row: &Value, site: &str) -> Option<Paper> {
    let id = row["id"].as_u64()?;
    let title = row["title"].as_str()?.to_string();
    let original = row["url"].as_str().map(String::from);
    let mut p = Paper {
        title,
        authors: row["authors"].as_str().map(normalize::split_authors).unwrap_or_default(),
        summary: row["abstract"].as_str().unwrap_or("").to_string(),
        url: original.clone(),
        venue: row["conference"].as_str().filter(|s| !s.is_empty()).map(String::from),
        date: row["published_date"]
            .as_str()
            .and_then(normalize::parse_date)
            .or_else(|| row["created_at"].as_str().and_then(normalize::parse_date)),
        tags: row["tags"]
            .as_array()
            .map(|a| a.iter().filter_map(|t| t.as_str().map(String::from)).collect())
            .unwrap_or_default(),
        sources: vec![host_of(site)],
        snark_express_id: Some(id),
        votes: row["vote_count"].as_i64(),
        incoming: row["incoming_relations"]
            .as_array()
            .map(|a| a.iter().filter_map(|t| t.as_str().map(String::from)).collect())
            .unwrap_or_default(),
        ..Paper::default()
    };
    if let Some(bib) = row["bib_entry"].as_str() {
        p.eprint = normalize::eprint_from_text(bib);
        p.arxiv = normalize::arxiv_from_text(bib);
        p.doi = normalize::doi_from_text(bib);
    }
    // Without a recognizable original link, the SNARK Express page is the
    // paper's address.
    if original.as_deref().is_none_or(str::is_empty) {
        p.url = Some(resolve_url(site, &format!("/paper/{id}")));
    }
    Some(p.finish())
}

/// The standing relations of one paper (`GET /api/relations?paper=ID`).
pub fn relations_from(v: &Value) -> Vec<Relation> {
    v["relations"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|r| {
                    Some(Relation {
                        kind: r["kind"].as_str()?.to_string(),
                        direction: r["direction"].as_str().unwrap_or("out").to_string(),
                        other_title: r["other"]["title"].as_str().unwrap_or("").to_string(),
                        other_url: r["other"]["url"].as_str().map(String::from),
                        other_snark_express_id: r["other"]["id"].as_u64(),
                        evidence: r["evidence"].as_str().filter(|s| !s.is_empty()).map(String::from),
                        note: r["note"].as_str().filter(|s| !s.is_empty()).map(String::from),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Syncs any paper site: SNARK Express through its API, others by feed
/// discovery.
pub fn sync_any(f: &dyn Fetcher, url: &str, api: Option<&str>, opts: &SyncOptions) -> SiteSync {
    if is_snark_express(url) { sync(f, url, api, opts) } else { sync_site(f, url, opts) }
}

/// The API origin to use for SNARK Express when it is not discovered:
/// `KURT_SNARK_EXPRESS_API`.
pub fn api_from_env() -> Option<String> {
    std::env::var("KURT_SNARK_EXPRESS_API").ok().filter(|s| !s.trim().is_empty())
}

/// Syncs SNARK Express through its API, falling back to feed discovery.
/// `api` overrides the API origin (e.g. from `KURT_SNARK_EXPRESS_API`).
pub fn sync(f: &dyn Fetcher, site: &str, api: Option<&str>, opts: &SyncOptions) -> SiteSync {
    let site = site.trim().trim_end_matches('/');
    let site = if site.contains("://") { site.to_string() } else { format!("https://{site}") };
    let mut attempts = Vec::new();
    let origin = match discover_api(f, &site, api, &mut attempts) {
        Ok(o) => o,
        Err(e) => {
            if e.host_unreachable() && api.is_none() {
                return SiteSync {
                    base: site.clone(),
                    source: host_of(&site),
                    endpoint: None,
                    format: None,
                    reachable: false,
                    papers: Vec::new(),
                    attempts,
                };
            }
            // Fall back to the RSS feeds and page links.
            let mut s = sync_site(f, &site, opts);
            attempts.append(&mut s.attempts);
            s.attempts = attempts;
            return s;
        }
    };
    let mut papers: Vec<Paper> = Vec::new();
    let mut offset = 0usize;
    loop {
        let url = format!("{origin}/api/papers?sort=new&limit={PAGE}&offset={offset}");
        let Ok(v) = get_json(f, &url, &mut attempts) else { break };
        let rows = v["papers"].as_array().cloned().unwrap_or_default();
        papers.extend(rows.iter().filter_map(|r| paper_from_row(r, &site)));
        offset += rows.len();
        let more = v["pagination"]["hasMore"].as_bool().unwrap_or(false);
        if !more || rows.is_empty() || papers.len() >= opts.max_papers {
            break;
        }
        std::thread::sleep(PAUSE);
    }
    // Relations, for the papers that have any (incoming ones are flagged in
    // the list; outgoing ones show up on the other end).
    let flagged: Vec<usize> = (0..papers.len()).filter(|&i| !papers[i].incoming.is_empty()).take(80).collect();
    for i in flagged {
        let Some(id) = papers[i].snark_express_id else { continue };
        std::thread::sleep(PAUSE);
        if let Ok(v) = get_json(f, &format!("{origin}/api/relations?paper={id}"), &mut attempts) {
            let rels = relations_from(&v);
            // Mirror the relation onto the other paper, if it was synced.
            for r in &rels {
                if let Some(other) = r.other_snark_express_id
                    && let Some(j) = papers.iter().position(|q| q.snark_express_id == Some(other))
                    && !papers[j].relations.iter().any(|x| x.kind == r.kind && x.other_snark_express_id == Some(id))
                {
                    let (title, url) = (papers[i].title.clone(), papers[i].url.clone());
                    papers[j].relations.push(Relation {
                        kind: r.kind.clone(),
                        direction: if r.direction == "in" { "out".into() } else { "in".into() },
                        other_title: title,
                        other_url: url,
                        other_snark_express_id: Some(id),
                        evidence: r.evidence.clone(),
                        note: r.note.clone(),
                    });
                }
            }
            papers[i].relations = rels;
        }
    }
    papers.truncate(opts.max_papers);
    SiteSync {
        base: site.clone(),
        source: host_of(&site),
        endpoint: Some(format!("{origin}/api/papers")),
        format: Some(Format::Json),
        reachable: true,
        papers,
        attempts,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_csp() {
        let html = r#"<meta http-equiv="Content-Security-Policy" content="default-src 'self'; connect-src 'self' https://api.example.org https://tex.example.net; worker-src 'self'">"#;
        assert_eq!(csp_connect_origins(html), vec!["https://api.example.org", "https://tex.example.net"]);
        assert!(csp_connect_origins("<html></html>").is_empty());
        assert!(is_snark_express("https://news.snark.express/"));
        assert!(is_snark_express("snark.express"));
        assert!(!is_snark_express("https://example.org"));
    }
}
