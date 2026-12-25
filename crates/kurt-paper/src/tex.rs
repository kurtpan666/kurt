//! Papers read from their LaTeX sources.
//!
//! The sources give what PDF text can only guess at: the exact statements,
//! which proof belongs to which statement, and which `\ref` points where.
//! The structure read by `kurt-tex` is mapped onto the same types the PDF
//! pipeline uses, anchored to files and lines instead of pages.

use kurt_kb::KnowledgeBase;
use kurt_tex::TexDoc;

use crate::segment::{Anchor, BibEntry, Element, ElementKind, ProofBlock, Section, Structure};
use crate::{Origin, PaperAnalysis, analyze_structure};

fn anchor(l: &kurt_tex::Loc) -> Anchor {
    Anchor { file: l.file, line: l.line, end_line: l.end_line }
}

fn merged(a: &[String], b: Option<&[String]>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for x in a.iter().chain(b.unwrap_or_default()) {
        if !out.contains(x) {
            out.push(x.clone());
        }
    }
    out
}

/// The structure of a LaTeX document, and the place of each of its text
/// chunks (`Structure::pages` holds the chunks).
pub fn structure_of(doc: &TexDoc) -> (Structure, Vec<Anchor>) {
    let sections = doc
        .sections
        .iter()
        .map(|s| Section {
            number: s.number.clone(),
            title: s.title.clone(),
            page: 0,
            level: s.level.max(1),
            order: 0,
            anchor: Some(anchor(&s.loc)),
        })
        .collect();
    let elements = doc
        .statements
        .iter()
        .filter_map(|st| {
            let kind = ElementKind::from_word(&st.kind)?;
            let proof = st.proof.as_ref();
            Some(Element {
                id: st.id.clone(),
                kind,
                number: st.number.clone(),
                title: st.title.clone(),
                page: 0,
                order: 0,
                section: st.section.clone(),
                statement: kurt_kb::normalize(&st.text),
                proof: proof.map(|p| ProofBlock {
                    page: 0,
                    end_page: 0,
                    text: kurt_kb::normalize(&p.text),
                    qed: true,
                    sketch: p.sketch,
                    anchor: Some(anchor(&p.loc)),
                }),
                refs: merged(&st.refs, proof.map(|p| p.refs.as_slice())),
                section_refs: st.section_refs.clone(),
                citations: merged(&st.cites, proof.map(|p| p.cites.as_slice())),
                anchor: Some(anchor(&st.loc)),
                label: st.label.clone(),
            })
        })
        .collect();
    let structure = Structure {
        title: doc.title.clone(),
        authors: doc.authors.clone(),
        abstract_text: doc.abstract_text.clone(),
        sections,
        elements,
        bibliography: doc.bibliography.iter().map(|b| BibEntry { key: b.key.clone(), text: b.text.clone() }).collect(),
        words: doc.words,
        pages: doc.chunks.iter().map(|c| kurt_kb::normalize(&c.text)).collect(),
    };
    (structure, doc.chunks.iter().map(|c| anchor(&c.loc)).collect())
}

/// Analyses a document read by `kurt-tex`.
pub fn analyze_tex(kb: &KnowledgeBase, doc: &TexDoc, id: &str) -> PaperAnalysis {
    let (structure, places) = structure_of(doc);
    analyze_structure(kb, structure, id, Origin::Tex { files: doc.files.clone(), places })
}
