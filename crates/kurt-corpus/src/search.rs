//! BM25 ranking over titles, authors, abstracts, tags and knowledge-base
//! topics. Topics are indexed as `concept:<id>` terms, so a query that
//! names a concept by any of its aliases ("IOP", "interactive oracle
//! proofs") finds papers about it however they phrase it. The last word of
//! a query counts from its first letters on, so that results settle while
//! it is typed.

use std::collections::HashMap;

use kurt_kb::KnowledgeBase;

use crate::bibtex;
use crate::paper::Paper;

const K1: f64 = 1.2;
const B: f64 = 0.75;

const STOPWORDS: [&str; 48] = [
    "a", "an", "and", "are", "as", "at", "be", "by", "can", "do", "for", "from", "has", "have", "how", "in", "into",
    "is", "it", "its", "of", "on", "or", "our", "over", "that", "the", "their", "then", "there", "these", "this", "to",
    "under", "us", "via", "was", "we", "what", "when", "where", "which", "while", "who", "with", "without", "you",
    "your",
];

/// Words of a question that say nothing of its subject.
const ASKING: [&str; 54] = [
    "about",
    "any",
    "anything",
    "best",
    "better",
    "between",
    "compare",
    "could",
    "did",
    "difference",
    "does",
    "exist",
    "exists",
    "explain",
    "find",
    "give",
    "gives",
    "good",
    "i",
    "know",
    "known",
    "latest",
    "learn",
    "literature",
    "many",
    "me",
    "mean",
    "means",
    "more",
    "most",
    "much",
    "need",
    "paper",
    "papers",
    "please",
    "possible",
    "read",
    "really",
    "recent",
    "result",
    "results",
    "should",
    "show",
    "some",
    "tell",
    "than",
    "understand",
    "vs",
    "want",
    "why",
    "will",
    "work",
    "works",
    "would",
];

/// What a question is about: "What is known about time-lock puzzles?" is
/// about "time-lock puzzles".
pub fn subject(question: &str) -> String {
    let asks = |w: &&str| {
        let plain = w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
        plain.is_empty() || ASKING.contains(&plain.as_str()) || STOPWORDS.contains(&plain.as_str())
    };
    // The end of a question is the end of its last word.
    let words: Vec<&str> = question.split_whitespace().filter(|w| !asks(w)).collect();
    if words.is_empty() { String::new() } else { words.join(" ") + "?" }
}

/// Lowercases, splits on non-alphanumerics, drops stopwords and folds
/// plurals ("proofs" → "proof", "properties" → "property").
pub fn tokenize(s: &str) -> Vec<String> {
    tokens(s).map(|(_, t)| t).collect()
}

/// An accent that follows its letter as a character of its own.
fn is_accent(c: char) -> bool {
    ('\u{300}'..='\u{36f}').contains(&c)
}

/// Text to compare names and words by: in lower case and without accents,
/// so that "damgard" finds Damgård.
pub(crate) fn folded(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().filter(|c| !is_accent(*c)) {
        match bibtex::plain_letter(c) {
            Some(plain) => out.push_str(plain),
            None => out.extend(c.to_lowercase()),
        }
    }
    out
}

/// The tokens of `s`, each with the byte offset where its word starts.
fn tokens(s: &str) -> impl Iterator<Item = (usize, String)> + '_ {
    s.split(|c: char| !c.is_alphanumeric() && !is_accent(c)).filter_map(move |raw| {
        let t = folded(raw);
        let lone_letter = t.chars().count() < 2 && !t.chars().all(|c| c.is_ascii_digit());
        if t.is_empty() || lone_letter || STOPWORDS.contains(&t.as_str()) {
            return None;
        }
        Some((raw.as_ptr() as usize - s.as_ptr() as usize, stem(&t)))
    })
}

/// Marks a term that stands for every word it begins.
const PREFIX: char = '*';

/// What a reader typed: the terms to score by, and for each word of the
/// query the terms that count as finding it.
#[derive(Debug, Clone, Default)]
pub struct Query {
    pub terms: Vec<(String, f64)>,
    words: Vec<Vec<usize>>,
    /// Text in quotation marks, to be found as it stands, but for capitals
    /// and accents.
    phrases: Vec<String>,
    /// Concepts of the knowledge base the query names.
    pub concepts: Vec<String>,
}

impl Query {
    pub fn new(kb: Option<&KnowledgeBase>, text: &str) -> Query {
        let (text, mentions) = match kb {
            Some(kb) => kb.lexicon().find_typed(text),
            None => (text.to_string(), Vec::new()),
        };
        let mut q = Query::default();
        let mut spans = Vec::new();
        for m in mentions {
            spans.push((m.start..m.end, q.term(format!("concept:{}", m.concept), 2.0)));
            if !q.concepts.contains(&m.concept) {
                q.concepts.push(m.concept);
            }
        }
        let unfinished = text.chars().next_back().is_some_and(char::is_alphanumeric);
        let mut words: Vec<(usize, String)> = tokens(&text).collect();
        words.dedup_by(|a, b| a.1 == b.1);
        for (k, (at, t)) in words.iter().enumerate() {
            let mut found_by = vec![q.term(t.clone(), 1.0)];
            if unfinished && k + 1 == words.len() && t.chars().count() >= 2 {
                found_by.push(q.term(format!("{t}{PREFIX}"), 0.6));
            }
            found_by.extend(spans.iter().filter(|(r, _)| r.contains(at)).map(|(_, i)| *i));
            q.words.push(found_by);
        }
        q.phrases = text
            .split('"')
            .skip(1)
            .step_by(2)
            .map(|p| folded(p.trim()))
            .filter(|p| p.contains(char::is_alphanumeric))
            .collect();
        // An opening quotation mark is still being typed after.
        if text.matches('"').count() % 2 == 1 {
            q.phrases.pop();
        }
        q
    }

    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }

    /// More than half of the words.
    pub fn most_words(&self) -> usize {
        self.words.len() / 2 + 1
    }

    fn term(&mut self, t: String, w: f64) -> usize {
        if let Some(i) = self.terms.iter().position(|(x, _)| *x == t) {
            return i;
        }
        self.terms.push((t, w));
        self.terms.len() - 1
    }

    /// Whether every quoted phrase occurs in the paper.
    pub fn quoted_in(&self, p: &Paper) -> bool {
        self.phrases.iter().all(|q| {
            [&p.title, &p.summary].iter().any(|t| folded(t).contains(q))
                || p.authors.iter().any(|a| folded(a).contains(q))
        })
    }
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
        let norm = 1.0 - B + B * d.len / self.avgdl.max(1e-9);
        let one = |t: &str, tf: f64| self.idf(t) * tf * (K1 + 1.0) / (tf + K1 * norm);
        terms
            .iter()
            .map(|(t, qw)| {
                qw * match t.strip_suffix(PREFIX) {
                    // Of the words it begins, the one that fits best.
                    Some(p) => words_from(d, p).map(|(w, tf)| one(w, tf)).fold(0.0, f64::max),
                    None => d.tf.get(t).map_or(0.0, |tf| one(t, *tf)),
                }
            })
            .sum()
    }

    /// The best matches of a query: the papers that have all of its words,
    /// or, when there are none, as many of them as any paper has.
    pub fn find(&self, q: &Query) -> Vec<(usize, f64)> {
        self.find_from(q, 0)
    }

    /// The same, if the best of them have at least `least` of the words.
    pub fn find_from(&self, q: &Query, least: usize) -> Vec<(usize, f64)> {
        let mut found = self.rank(&q.terms);
        let has = |i: usize, t: usize| self.docs.get(i).is_some_and(|d| contains(d, &q.terms[t].0));
        let covered = |i: usize| q.words.iter().filter(|w| w.iter().any(|t| has(i, *t))).count();
        let covered: Vec<usize> = found.iter().map(|(i, _)| covered(*i)).collect();
        let most = covered.iter().copied().max().unwrap_or(0);
        if most < least {
            return Vec::new();
        }
        let mut k = 0;
        found.retain(|_| {
            k += 1;
            covered[k - 1] == most
        });
        found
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
        terms.iter().filter(|(t, _)| contains(d, t)).map(|(t, _)| t.clone()).collect()
    }
}

/// The words of a document that start with `prefix`.
fn words_from<'a>(d: &'a Doc, prefix: &'a str) -> impl Iterator<Item = (&'a str, f64)> {
    d.tf.iter().filter(move |(w, _)| w.starts_with(prefix) && !w.contains(':')).map(|(w, tf)| (w.as_str(), *tf))
}

fn contains(d: &Doc, term: &str) -> bool {
    match term.strip_suffix(PREFIX) {
        Some(p) => words_from(d, p).next().is_some(),
        None => d.tf.contains_key(term),
    }
}

/// The sentence of `text` that contains the most query terms, trimmed to
/// about 300 characters.
pub fn snippet(text: &str, terms: &[(String, f64)]) -> String {
    let words: Vec<&str> = terms.iter().filter(|(t, _)| !t.starts_with("concept:")).map(|(t, _)| t.as_str()).collect();
    let mut best = ("", 0usize);
    for sentence in text.split_inclusive(['.', '?', '!']) {
        let toks = tokenize(sentence);
        let found = |t: &str| words.iter().any(|w| w.strip_suffix(PREFIX).map_or(*w == t, |p| t.starts_with(p)));
        let hits = toks.iter().filter(|t| found(t)).count();
        if hits > best.1 || best.0.is_empty() {
            best = (sentence, hits);
        }
    }
    let s = best.0.trim();
    if s.chars().count() <= 300 {
        s.to_string()
    } else {
        let cut: String = s.chars().take(297).collect();
        // Not in the middle of a formula: half of one cannot be read.
        let whole = match cut.rfind('$') {
            Some(at) if cut.matches('$').count() % 2 == 1 => &cut[..at],
            _ => &cut,
        };
        format!("{}...", whole.trim_end())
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
    fn names_are_found_without_their_accents() {
        let by = |title: &str, author: &str| Paper { authors: vec![author.into()], ..paper(title, "", &[]) };
        let papers =
            [by("Hash functions", "Ivan Damgård"), by("Circuits", "Johan Ha\u{30a}stad"), by("Łódź", "J. Groß")];
        let idx = Index::build(&papers);
        let find = |q: &str| idx.find(&Query::new(None, q)).into_iter().map(|(i, _)| i).collect::<Vec<_>>();
        for (q, i) in
            [("damgard", 0), ("Damgård", 0), ("DAMGA", 0), ("hastad", 1), ("Håstad", 1), ("lodz", 2), ("gross", 2)]
        {
            assert_eq!(find(q), [i], "{q}");
        }
        assert!(Query::new(None, "\"ivan damgard\"").quoted_in(&papers[0]));
        assert!(Query::new(None, "\"Johan Håstad\"").quoted_in(&papers[1]));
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
        // Every word has to be there, the last one from its first letters on.
        let find = |q: &str| idx.find(&Query::new(None, q)).into_iter().map(|(i, _)| i).collect::<Vec<_>>();
        assert_eq!(find("polynomial commitments"), [0]);
        assert_eq!(find("commit").len(), 2);
        assert_eq!(find("commit "), [0usize; 0], "a finished word is itself");
        assert_eq!(find("nova fold"), [1]);
        assert_eq!(find("functions of nova and r1cs"), [1], "as many words as any paper has");
        assert!(Query::new(None, "\"one-way functions\"").quoted_in(&papers[2]));
        assert!(!Query::new(None, "\"functions one-way\"").quoted_in(&papers[2]));
        assert!(Query::new(None, "\"functions one").quoted_in(&papers[1]), "still being typed");
        let q = vec![("concept:folding".to_string(), 1.0)];
        assert_eq!(idx.rank(&q)[0].0, 1);
        assert_eq!(
            snippet("First sentence. Nova folds R1CS instances quickly. Last.", &[("nova".into(), 1.0)]),
            "Nova folds R1CS instances quickly."
        );
    }
}
