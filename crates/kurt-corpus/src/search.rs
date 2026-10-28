//! BM25 ranking over titles, authors, abstracts, tags and knowledge-base
//! topics. Topics are indexed as `concept:<id>` terms, so a query that
//! names a concept by any of its aliases ("IOP", "interactive oracle
//! proofs") finds papers about it however they phrase it.

use std::collections::HashMap;

use crate::paper::Paper;

const K1: f64 = 1.2;
const B: f64 = 0.75;

const STOPWORDS: [&str; 48] = [
    "a", "an", "and", "are", "as", "at", "be", "by", "can", "do", "for", "from", "has", "have", "how", "in", "into",
    "is", "it", "its", "of", "on", "or", "our", "over", "that", "the", "their", "then", "there", "these", "this", "to",
    "under", "us", "via", "was", "we", "what", "when", "where", "which", "while", "who", "with", "without", "you",
    "your",
];

/// Lowercases, splits on non-alphanumerics, drops stopwords and folds
/// plurals ("proofs" → "proof", "properties" → "property").
pub fn tokenize(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    for raw in s.split(|c: char| !c.is_alphanumeric()) {
        if raw.is_empty() {
            continue;
        }
        let t = raw.to_lowercase();
        if t.chars().count() < 2 && !t.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        if STOPWORDS.contains(&t.as_str()) {
            continue;
        }
        out.push(stem(&t));
    }
    out
}

fn stem(t: &str) -> String {
    let n = t.len();
    if n > 4 && t.ends_with("ies") {
        return format!("{}y", &t[..n - 3]);
    }
    if n > 3 && t.ends_with('s') && !t.ends_with("ss") && !t.ends_with("us") && !t.ends_with("is") && t.is_ascii() {
        return t[..n - 1].to_string();
    }
    t.to_string()
}

#[derive(Debug, Default, Clone)]
struct Doc {
    tf: HashMap<String, f64>,
    len: f64,
}

/// An inverted index over a corpus snapshot.
#[derive(Debug, Default, Clone)]
pub struct Index {
    docs: Vec<Doc>,
    df: HashMap<String, usize>,
    avgdl: f64,
}

impl Index {
    pub fn build(papers: &[Paper]) -> Index {
        let mut docs = Vec::with_capacity(papers.len());
        let mut df: HashMap<String, usize> = HashMap::new();
        for p in papers {
            let mut d = Doc::default();
            let mut add = |text: &str, w: f64| {
                for t in tokenize(text) {
                    *d.tf.entry(t).or_default() += w;
                    d.len += w;
                }
            };
            add(&p.title, 3.0);
            add(&p.authors.join(" "), 2.0);
            add(&p.summary, 1.0);
            add(&p.tags.join(" "), 2.0);
            if let Some(v) = &p.venue {
                add(v, 1.0);
            }
            for (rank, c) in p.topics.iter().enumerate() {
                // Earlier topics carry more weight.
                let w = if rank < 3 { 3.0 } else { 1.5 };
                *d.tf.entry(format!("concept:{c}")).or_default() += w;
                d.len += w;
            }
            for t in d.tf.keys() {
                *df.entry(t.clone()).or_default() += 1;
            }
            docs.push(d);
        }
        let avgdl = if docs.is_empty() { 0.0 } else { docs.iter().map(|d| d.len).sum::<f64>() / docs.len() as f64 };
        Index { docs, df, avgdl }
    }

    pub fn len(&self) -> usize {
        self.docs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.docs.is_empty()
    }

    fn idf(&self, term: &str) -> f64 {
        let n = self.docs.len() as f64;
        let df = self.df.get(term).copied().unwrap_or(0) as f64;
        (1.0 + (n - df + 0.5) / (df + 0.5)).ln()
    }

    /// BM25 score of document `i` for weighted query terms.
    pub fn score(&self, i: usize, terms: &[(String, f64)]) -> f64 {
        let Some(d) = self.docs.get(i) else { return 0.0 };
        let mut s = 0.0;
        for (t, qw) in terms {
            let Some(tf) = d.tf.get(t) else { continue };
            let norm = 1.0 - B + B * d.len / self.avgdl.max(1e-9);
            s += qw * self.idf(t) * tf * (K1 + 1.0) / (tf + K1 * norm);
        }
        s
    }

    /// Scores every document; returns (index, score) with positive scores.
    pub fn rank(&self, terms: &[(String, f64)]) -> Vec<(usize, f64)> {
        let mut out: Vec<(usize, f64)> =
            (0..self.docs.len()).map(|i| (i, self.score(i, terms))).filter(|(_, s)| *s > 0.0).collect();
        out.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        out
    }

    /// Which query terms document `i` contains.
    pub fn matched(&self, i: usize, terms: &[(String, f64)]) -> Vec<String> {
        let Some(d) = self.docs.get(i) else { return Vec::new() };
        terms.iter().filter(|(t, _)| d.tf.contains_key(t)).map(|(t, _)| t.clone()).collect()
    }
}

/// The sentence of `text` that contains the most query terms, trimmed to
/// about 300 characters.
pub fn snippet(text: &str, terms: &[(String, f64)]) -> String {
    let words: Vec<&str> = terms.iter().filter(|(t, _)| !t.starts_with("concept:")).map(|(t, _)| t.as_str()).collect();
    let mut best = ("", 0usize);
    for sentence in text.split_inclusive(['.', '?', '!']) {
        let toks = tokenize(sentence);
        let hits = toks.iter().filter(|t| words.contains(&t.as_str())).count();
        if hits > best.1 || best.0.is_empty() {
            best = (sentence, hits);
        }
    }
    let s = best.0.trim();
    if s.chars().count() <= 300 {
        s.to_string()
    } else {
        let cut: String = s.chars().take(297).collect();
        format!("{}...", cut.trim_end())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paper(title: &str, summary: &str, topics: &[&str]) -> Paper {
        Paper {
            id: title.into(),
            title: title.into(),
            summary: summary.into(),
            topics: topics.iter().map(|s| s.to_string()).collect(),
            ..Paper::default()
        }
    }

    #[test]
    fn tokenizes_and_stems() {
        assert_eq!(
            tokenize("Succinct Arguments for the Properties of SNARKs"),
            vec!["succinct", "argument", "property", "snark"]
        );
        assert_eq!(tokenize("NP is in P/poly?"), vec!["np", "poly"]);
    }

    #[test]
    fn ranks_by_bm25_and_concepts() {
        let papers = vec![
            paper(
                "Lattice-based polynomial commitments",
                "We build a polynomial commitment from SIS.",
                &["pcs", "sis"],
            ),
            paper("Folding schemes", "Nova folds R1CS instances.", &["folding", "nova"]),
            paper("A note on commitments", "Commitments from one-way functions.", &["commitment"]),
        ];
        let idx = Index::build(&papers);
        let q: Vec<(String, f64)> = tokenize("polynomial commitments").into_iter().map(|t| (t, 1.0)).collect();
        let r = idx.rank(&q);
        assert_eq!(r[0].0, 0);
        let q = vec![("concept:folding".to_string(), 1.0)];
        assert_eq!(idx.rank(&q)[0].0, 1);
        assert_eq!(
            snippet("First sentence. Nova folds R1CS instances quickly. Last.", &[("nova".into(), 1.0)]),
            "Nova folds R1CS instances quickly."
        );
    }
}
