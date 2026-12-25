//! The close reading of the paper on the example desk, from its LaTeX
//! source and from its PDF.

#![allow(clippy::unwrap_used)]

use kurt_kb::KnowledgeBase;
use kurt_paper::{Footing, PaperAnalysis};

const DESK: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/desk");

fn from_tex(kb: &KnowledgeBase) -> PaperAnalysis {
    let load = |p: &str| std::fs::read_to_string(format!("{DESK}/{p}")).ok();
    let doc = kurt_tex::parse("paper.tex", &load("paper.tex").unwrap(), &load);
    kurt_paper::analyze_tex(kb, &doc, "desk")
}

#[test]
fn the_desk_paper_read_closely() {
    let kb = KnowledgeBase::load().unwrap();
    let r = from_tex(&kb).reading;

    // Naor's commitment: proved here, over a lemma that is taken from HILL.
    let t = &r.statements["theorem-3.2"];
    assert_eq!(t.footing, Footing::Proved);
    assert_eq!(t.standing, "Proved here; results taken from [HILL99].");
    let lemma = t.rests_on.iter().find(|s| s.element == "lemma-2.4").unwrap();
    assert_eq!((lemma.footing, lemma.direct), (Footing::Cited, true));
    // Its two parts, and the hops with what each is for.
    let parts: Vec<&str> = t.steps.iter().filter_map(|s| s.part.as_deref()).collect();
    assert_eq!(parts, ["Binding", "Hiding"]);
    let hop = t.steps.iter().find(|s| s.text.starts_with("In Game G_1")).unwrap();
    assert_eq!(hop.role, Some("bounds a hop"));
    assert_eq!(hop.refs, ["lemma-2.4", "definition-2.2"]);
    assert_eq!(hop.games, ["G1", "G0"]);
    // The generator is used in both of those hops.
    let prg = t.hypotheses.iter().find(|h| h.concept == "prg").unwrap();
    assert_eq!(prg.steps.len(), 2);
    assert!(t.notes.is_empty(), "{:?}", t.notes);

    // Fiat-Shamir: the proof programs the oracle, so the model is used.
    let t = &r.statements["theorem-3.3"];
    assert_eq!(t.imports, ["PS00"]);
    assert!(t.hypotheses.iter().all(|h| !h.steps.is_empty()), "{:?}", t.hypotheses);

    // The false theorem is only sketched, and the reading says so first.
    let t = &r.statements["theorem-4.1"];
    assert_eq!(t.footing, Footing::Sketched);
    assert_eq!(r.notes[0].element, "theorem-4.1");
    assert_eq!(r.notes[0].kind, "sketch");
    assert_eq!(r.main, ["theorem-3.3", "theorem-4.1"]);

    let hill = r.imports.iter().find(|i| i.key == "HILL99").unwrap();
    assert_eq!(hill.used_in, ["lemma-2.4"]);
    assert!(hill.text.contains("Pseudorandom Generator"));
}

#[test]
fn the_pdf_reads_like_the_source() {
    let kb = KnowledgeBase::load().unwrap();
    let source = from_tex(&kb).reading;
    let bytes = std::fs::read(format!("{DESK}/paper.pdf")).unwrap();
    let text = kurt_paper::extract(&bytes).unwrap();
    let pdf = kurt_paper::analyze(&kb, &text, "pdf").reading;
    assert_eq!(pdf.main, source.main);
    assert_eq!(pdf.footing, source.footing);
    for (id, s) in &source.statements {
        let p = &pdf.statements[id];
        assert_eq!(p.standing, s.standing, "{id}");
        assert_eq!(p.imports, s.imports, "{id}");
        let refs = |x: &kurt_paper::Explanation| x.steps.iter().flat_map(|s| s.refs.clone()).collect::<Vec<_>>();
        assert_eq!(refs(p), refs(s), "{id}");
    }
}
