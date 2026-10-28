//! The offline seed corpus: every paper in the knowledge base's
//! bibliography. Its identifiers were checked when the knowledge base was
//! written, so the seed works without network access and links each paper
//! to the facts it is the source of.

use kurt_kb::KnowledgeBase;

use crate::paper::Paper;

pub const SEED_SOURCE: &str = "kb";

pub fn seed_papers(kb: &KnowledgeBase) -> Vec<Paper> {
    let mut out = Vec::new();
    for (key, r) in kb.refs() {
        let id = match (&r.eprint, &r.arxiv) {
            (Some(e), _) => format!("eprint:{e}"),
            (None, Some(a)) => format!("arxiv:{a}"),
            _ => format!("kb:{key}"),
        };
        let p = Paper {
            id,
            title: r.title.clone(),
            authors: r.authors.clone(),
            eprint: r.eprint.clone(),
            arxiv: r.arxiv.clone(),
            url: r.url.clone(),
            date: Some(r.year.to_string()),
            venue: Some(r.venue.clone()),
            sources: vec![SEED_SOURCE.to_string()],
            kb_ref: Some(key.clone()),
            ..Paper::default()
        };
        out.push(p.finish());
    }
    out
}
