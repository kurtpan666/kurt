//! # kurt-paper
//!
//! Reading a cryptography paper the way a careful referee would: extract the
//! text, decompose it into definitions, theorems, lemmas and proofs, recover
//! the dependency graph, recognise the concepts, assumptions, models and
//! techniques it uses, extract its claims, confront them with the knowledge
//! base, and go through each proof sentence by sentence. The output is a
//! [`PaperAnalysis`], which the application shows beside the paper.

/// Changes whenever the reading of a PDF changes, so that cached analyses
/// made by an older reader are not reused.
pub const READER_VERSION: u32 = 6;

pub mod arrange;
pub mod claims;
pub mod critique;
pub mod explain;
pub mod extract;
pub mod file;
mod font;
pub mod games;
pub mod glyphs;
pub mod layout;
mod lexer;
mod math;
mod page;
pub mod segment;
pub mod tex;

use std::collections::{BTreeMap, BTreeSet};

use kurt_kb::{Kind, KnowledgeBase, Mention};
use kurt_kernel::Term;
use serde::Serialize;
use sha2::{Digest, Sha256};

pub use claims::{Claim, Piece, extract_claim};
pub use critique::{AdviceItem, CheckStatus, ClaimCheck, ClaimReport, Direction};
pub use explain::{Explanation, Footing, Reading};
pub use extract::{ExtractError, ExtractedText, PdfMeta, extract, has_pdftotext, page_count};
pub use games::{GameSketch, SketchCheck, game_names};
pub use segment::{Anchor, BibEntry, Element, ElementKind, ProofBlock, Section, Structure, segment};
pub use tex::{analyze_tex, structure_of};

/// A stable identifier for a paper: the first 16 hex digits of SHA-256.
pub fn paper_id(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    hex::encode(h.finalize())[..16].to_string()
}

#[derive(Clone, Debug, Serialize)]
pub struct ElementReport {
    #[serde(flatten)]
    pub element: Element,
    pub heading: String,
    /// Concepts in the statement.
    pub concepts: Vec<String>,
    /// Concepts in the proof.
    pub proof_concepts: Vec<String>,
    pub techniques: Vec<String>,
    pub games: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub claim: Option<Claim>,
    /// A short prefix of the statement for locating it in the PDF.
    pub snippet: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct ConceptUse {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub count: usize,
    /// Pages of a PDF on which the concept occurs.
    pub pages: Vec<usize>,
    /// LaTeX sources: the paragraphs in which it occurs.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub places: Vec<Anchor>,
    pub in_statements: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct DepNode {
    pub id: String,
    pub label: String,
    pub kind: String,
    pub page: usize,
    pub proved: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct DepEdge {
    pub from: String,
    pub to: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct DepGraph {
    pub nodes: Vec<DepNode>,
    pub edges: Vec<DepEdge>,
}

#[derive(Clone, Debug, Serialize)]
pub struct PaperAnalysis {
    pub id: String,
    /// `pdf` or `tex`.
    pub source: &'static str,
    /// LaTeX sources: the files of the document, the root first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    pub title: String,
    pub authors: Vec<String>,
    pub abstract_text: String,
    pub pages: usize,
    pub extraction: String,
    pub words: usize,
    pub sections: Vec<Section>,
    pub elements: Vec<ElementReport>,
    pub graph: DepGraph,
    pub concepts: Vec<ConceptUse>,
    /// Hypotheses asserted to the knowledge base.
    pub facts: Vec<String>,
    pub claims: Vec<ClaimReport>,
    pub advice: Vec<AdviceItem>,
    pub directions: Vec<Direction>,
    pub game_sketches: Vec<GameSketch>,
    /// A close reading of every statement: what it rests on and how its proof
    /// goes.
    pub reading: Reading,
    pub bibliography: Vec<BibEntry>,
    pub warnings: Vec<String>,
    pub kb_digest: String,
}

/// Runs the full pipeline on extracted text.
pub fn analyze(kb: &KnowledgeBase, text: &ExtractedText, id: &str) -> PaperAnalysis {
    let title = text.meta.heading.as_deref().or(text.meta.title.as_deref());
    let structure = segment(&text.pages, title);
    analyze_structure(kb, structure, id, Origin::Pdf { pages: text.pages.len(), method: text.method.clone() })
}

/// Where a structure came from.
#[derive(Clone, Debug)]
pub enum Origin {
    Pdf {
        pages: usize,
        method: String,
    },
    /// LaTeX sources; `places[i]` anchors `structure.pages[i]`.
    Tex {
        files: Vec<String>,
        places: Vec<Anchor>,
    },
}

/// The pipeline shared by PDFs and LaTeX sources: concepts, claims, the
/// dependency graph, advice, directions and game sequences.
pub fn analyze_structure(kb: &KnowledgeBase, structure: Structure, id: &str, origin: Origin) -> PaperAnalysis {
    let mut warnings = Vec::new();
    if structure.elements.is_empty() {
        warnings
            .push("no numbered definitions, theorems or lemmas were recognised; concept-level analysis only".into());
    }

    // Concept occurrences per page.
    let mut uses: BTreeMap<String, ConceptUse> = BTreeMap::new();
    for (pi, page) in structure.pages.iter().enumerate() {
        for m in kb.lexicon().find_normalized(page) {
            let Some(c) = kb.concept(&m.concept) else { continue };
            let u = uses.entry(m.concept.clone()).or_insert_with(|| ConceptUse {
                id: c.id.clone(),
                name: c.name.clone(),
                kind: c.kind,
                count: 0,
                pages: Vec::new(),
                places: Vec::new(),
                in_statements: 0,
            });
            u.count += 1;
            match &origin {
                Origin::Pdf { .. } => {
                    if u.pages.last() != Some(&(pi + 1)) {
                        u.pages.push(pi + 1);
                    }
                }
                Origin::Tex { places, .. } => {
                    if let Some(a) = places.get(pi)
                        && u.places.last() != Some(a)
                    {
                        u.places.push(*a);
                    }
                }
            }
        }
    }

    let ids_of = |ms: &[Mention]| -> Vec<String> {
        let mut v: Vec<String> = Vec::new();
        for m in ms {
            if !v.contains(&m.concept) {
                v.push(m.concept.clone());
            }
        }
        v
    };

    let mut elements = Vec::new();
    let mut sketches = Vec::new();
    for e in &structure.elements {
        let (_, sm) = kb.lexicon().find(&e.statement);
        let concepts = ids_of(&sm);
        for c in &concepts {
            if let Some(u) = uses.get_mut(c) {
                u.in_statements += 1;
            }
        }
        let (proof_concepts, games) = match &e.proof {
            Some(p) => {
                let (_, pm) = kb.lexicon().find(&p.text);
                (ids_of(&pm), game_names(&p.text))
            }
            None => (Vec::new(), Vec::new()),
        };
        let techniques: Vec<String> = concepts
            .iter()
            .chain(proof_concepts.iter())
            .filter(|c| kb.concept(c).is_some_and(|x| x.kind == Kind::Technique))
            .cloned()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let claim = if e.kind.is_provable() || [ElementKind::Construction, ElementKind::Conjecture].contains(&e.kind) {
            let mut c = extract_claim(kb, &e.id, &e.statement);
            c.open |= e.kind == ElementKind::Conjecture;
            (!c.is_empty()).then_some(c)
        } else {
            None
        };
        if let Some(p) = &e.proof
            && games.len() >= 2
        {
            let place = match (&p.anchor, e.page) {
                (Some(a), _) => format!(" (line {})", a.line),
                (None, page) if page > 0 => format!(" (page {page})"),
                _ => String::new(),
            };
            if let Some(sk) =
                games::sketch(&e.id, &critique::claim_symbol(&e.id), &e.heading(), &place, &e.statement, &p.text)
            {
                sketches.push(sk);
            }
        }
        elements.push(ElementReport {
            heading: e.heading(),
            snippet: e.statement.chars().take(90).collect(),
            element: e.clone(),
            concepts,
            proof_concepts,
            techniques,
            games,
            claim,
        });
    }

    // Dependency graph: edge from a used element to the element using it.
    let nodes = structure
        .elements
        .iter()
        .map(|e| DepNode {
            id: e.id.clone(),
            label: format!("{} {}", e.kind.label(), e.number),
            kind: e.kind.as_str().to_string(),
            page: e.page,
            proved: e.proof.is_some(),
        })
        .collect();
    let mut edges = Vec::new();
    for e in &structure.elements {
        for r in &e.refs {
            edges.push(DepEdge { from: r.clone(), to: e.id.clone() });
        }
    }

    // Facts for the knowledge base.
    let mut facts: Vec<(String, Vec<String>)> = Vec::new();
    let push = |facts: &mut Vec<(String, Vec<String>)>, p: &str, args: Vec<String>| {
        if !facts.iter().any(|(q, a)| q == p && *a == args) {
            facts.push((p.to_string(), args));
        }
    };
    let in_proofs: BTreeSet<String> =
        elements.iter().flat_map(|e| e.concepts.iter().chain(e.proof_concepts.iter()).cloned()).collect();
    for u in uses.values() {
        push(&mut facts, "mentions", vec![u.id.clone()]);
        let central = in_proofs.contains(&u.id) || u.count >= 2;
        match u.kind {
            Kind::Model
                if (central && u.id != "standard_model") || (u.id == "standard_model" && u.in_statements > 0) =>
            {
                push(&mut facts, "uses_model", vec![u.id.clone()])
            }
            Kind::Technique => push(&mut facts, "uses_technique", vec![u.id.clone()]),
            Kind::Assumption if central => push(&mut facts, "uses_assumption", vec![u.id.clone()]),
            Kind::Construction if central => push(&mut facts, "uses_construction", vec![u.id.clone()]),
            _ => {}
        }
    }
    let abstract_mentions: BTreeSet<String> =
        kb.lexicon().find(&structure.abstract_text).1.into_iter().map(|m| m.concept).collect();
    for q in uses.values().filter(|u| u.kind == Kind::Question) {
        if abstract_mentions.contains(&q.id) || q.in_statements > 0 {
            push(&mut facts, "targets_question", vec![q.id.clone()]);
        }
    }
    let mut claim_reports = Vec::new();
    for e in &elements {
        let Some(c) = &e.claim else { continue };
        let k = critique::claim_symbol(&c.element);
        let report = critique::check_claim(kb, c);
        claim_reports.push(report.clone());
        if c.open {
            continue;
        }
        for a in &c.assumptions {
            push(&mut facts, "uses_assumption", vec![a.clone()]);
        }
        for m in &c.models {
            push(&mut facts, "uses_model", vec![m.clone()]);
        }
        for s in c.subjects.iter().chain(c.uses.iter()) {
            push(&mut facts, "uses_construction", vec![s.clone()]);
        }
        // A separation is no attempt at the construction.
        if c.negative {
            continue;
        }
        for p in &c.achieves {
            push(&mut facts, "targets", vec![p.clone()]);
            push(&mut facts, "claim_achieves", vec![k.clone(), p.clone()]);
        }
        if c.black_box == Some(true) {
            push(&mut facts, "claim_black_box", vec![k.clone()]);
        }
        for z in &report.sources {
            push(&mut facts, "claim_source", vec![k.clone(), z.clone()]);
        }
    }

    let hyp_strings = critique::hypothesis_strings(&facts);
    let hyps: Vec<Term> =
        facts.iter().map(|(p, args)| Term::app(p, args.iter().map(|a| Term::sym(a)).collect())).collect();
    let advice = match kb.model_with(&hyps) {
        Ok(model) => critique::advice(kb, &model),
        Err(e) => {
            warnings.push(format!("knowledge-base reasoning failed: {e}"));
            Vec::new()
        }
    };
    let mentioned: Vec<String> = uses.keys().cloned().collect();
    let directions = critique::directions(kb, &claim_reports, &mentioned);

    let reading = explain::read(kb, &elements, &sketches, &structure.bibliography);

    let mut concepts: Vec<ConceptUse> = uses.into_values().collect();
    concepts.sort_by(|a, b| b.in_statements.cmp(&a.in_statements).then(b.count.cmp(&a.count)));

    let (source, files, pages, extraction) = match origin {
        Origin::Pdf { pages, method } => ("pdf", Vec::new(), pages, method),
        Origin::Tex { files, .. } => ("tex", files, 0, "LaTeX source".to_string()),
    };
    PaperAnalysis {
        id: id.to_string(),
        source,
        files,
        title: structure.title.clone(),
        authors: structure.authors.clone(),
        abstract_text: structure.abstract_text.clone(),
        pages,
        extraction,
        words: structure.words,
        sections: structure.sections.clone(),
        elements,
        graph: DepGraph { nodes, edges },
        concepts,
        facts: hyp_strings,
        claims: claim_reports,
        advice,
        directions,
        game_sketches: sketches,
        reading,
        bibliography: structure.bibliography.clone(),
        warnings,
        kb_digest: kb.theory().digest().to_string(),
    }
}

/// Analyses a single snippet of text (e.g. a selection in the PDF viewer).
#[derive(Clone, Debug, Serialize)]
pub struct SnippetAnalysis {
    pub text: String,
    pub mentions: Vec<Mention>,
    pub claim: Claim,
    pub check: ClaimReport,
    pub advice: Vec<AdviceItem>,
    pub games: Vec<String>,
}

pub fn analyze_snippet(kb: &KnowledgeBase, text: &str) -> SnippetAnalysis {
    let (norm, mentions) = kb.lexicon().find(text);
    let claim = extract_claim(kb, "selection", &norm);
    let check = critique::check_claim(kb, &claim);
    let mut hyps: Vec<Term> = Vec::new();
    let mut seen = BTreeSet::new();
    for m in &mentions {
        if !seen.insert(m.concept.clone()) {
            continue;
        }
        hyps.push(Term::app("mentions", vec![Term::sym(&m.concept)]));
        if let Some(c) = kb.concept(&m.concept) {
            let pred = match c.kind {
                Kind::Model => Some("uses_model"),
                Kind::Assumption => Some("uses_assumption"),
                Kind::Technique => Some("uses_technique"),
                Kind::Construction => Some("uses_construction"),
                _ => None,
            };
            if let Some(p) = pred {
                hyps.push(Term::app(p, vec![Term::sym(&m.concept)]));
            }
        }
    }
    // A separation is no attempt at the construction.
    if !claim.negative && !claim.open {
        for p in &claim.achieves {
            hyps.push(Term::app("targets", vec![Term::sym(p)]));
            hyps.push(Term::app("claim_achieves", vec![Term::sym("selection"), Term::sym(p)]));
        }
        for z in &check.sources {
            hyps.push(Term::app("claim_source", vec![Term::sym("selection"), Term::sym(z)]));
        }
        if claim.black_box == Some(true) {
            hyps.push(Term::app("claim_black_box", vec![Term::sym("selection")]));
        }
    }
    let advice = kb.model_with(&hyps).map(|m| critique::advice(kb, &m)).unwrap_or_default();
    SnippetAnalysis { games: game_names(&norm), text: norm, mentions, claim, check, advice }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claim_symbols() {
        assert_eq!(critique::claim_symbol("theorem-3.1"), "theorem_3_1");
        assert_eq!(critique::claim_symbol("3"), "claim_3");
    }
}
