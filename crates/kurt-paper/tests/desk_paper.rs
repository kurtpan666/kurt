//! The example paper in `examples/desk`, analysed from its LaTeX sources and
//! from the PDF compiled from them.

use std::path::PathBuf;

use kurt_kb::{KnowledgeBase, Severity};
use kurt_paper::{CheckStatus, analyze, analyze_tex, extract, paper_id};

fn desk() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/desk")
}

fn load(path: &str) -> Option<String> {
    std::fs::read_to_string(desk().join(path)).ok()
}

#[test]
fn from_latex_sources() {
    let kb = KnowledgeBase::load().unwrap();
    let text = load("paper.tex").unwrap();
    let doc = kurt_tex::parse("paper.tex", &text, &load);
    let a = analyze_tex(&kb, &doc, "desk");
    assert_eq!(a.source, "tex");
    assert_eq!(a.files, vec!["paper.tex"]);
    assert_eq!(a.title, "Commitments from Pseudorandomness, and a Suspicious Encryption Scheme");
    assert_eq!(a.elements.len(), 8);
    assert!(a.warnings.is_empty(), "{:?}", a.warnings);

    // Statements are anchored to lines and keep their labels.
    let naor = a.elements.iter().find(|e| e.element.id == "theorem-3.2").unwrap();
    let at = naor.element.anchor.unwrap();
    assert!(text.lines().nth(at.line as usize - 1).unwrap().contains("\\begin{theorem}\\label{thm:naor}"));
    assert_eq!(naor.element.label.as_deref(), Some("thm:naor"));
    assert_eq!(naor.element.refs, vec!["construction-3.1", "lemma-2.4", "definition-2.2"]);
    assert!(naor.concepts.contains(&"prg".to_string()) && naor.concepts.contains(&"commitment".to_string()));

    // The dependency graph follows \ref: an edge from what is used.
    let edge = |from: &str, to: &str| a.graph.edges.iter().any(|e| e.from == from && e.to == to);
    assert!(edge("lemma-2.4", "theorem-3.2"));
    assert!(edge("construction-3.1", "theorem-3.2"));
    assert!(edge("theorem-3.2", "theorem-4.1"));
    assert!(edge("definition-2.2", "lemma-2.4"));

    // Naor's commitment is a known result; the last theorem is ruled out.
    let known = a.claims.iter().find(|c| c.claim.element == "theorem-3.2").expect("claim of theorem 3.2");
    assert_eq!(known.claim.assumptions, vec!["prg"]);
    assert!(
        known.checks.iter().any(|c| c.status == CheckStatus::Known && c.proof.as_ref().is_some_and(|p| p.verified))
    );
    let bad = a.claims.iter().find(|c| c.claim.element == "theorem-4.1").expect("claim of theorem 4.1");
    assert_eq!(bad.claim.assumptions, vec!["owf"]);
    assert_eq!(bad.claim.black_box, Some(true));
    let check = bad.checks.iter().find(|c| c.target == "pke").unwrap();
    assert_eq!(check.status, CheckStatus::Separated);
    assert_eq!(check.severity, Severity::Critical);
    let proof = check.proof.as_ref().unwrap();
    assert!(proof.verified);
    // One of several separation chains; each cites the literature.
    assert!(!proof.citations.is_empty());
    assert!(a.advice.iter().any(|x| x.severity == Severity::Critical));
    assert!(a.advice.iter().any(|x| x.key == "forking_loss"));

    // The game sequence of the hiding proof is read and its bounds add up
    // to what the theorem claims.
    let sk = a.game_sketches.iter().find(|s| s.element == "theorem-3.2").expect("games of theorem 3.2");
    assert_eq!(sk.games, vec!["G0", "G1", "G2", "G3"]);
    assert_eq!((sk.hops_read, sk.hops), (3, 3), "{}", sk.draft);
    let c = sk.check.as_ref().expect("the draft checks");
    assert_eq!(c.derived, "Adv[PRG](D1) + Adv[PRG](D2)");
    assert_eq!(c.claim_holds, Some(true));
    // The sketch for the false theorem names its hybrids but proves nothing.
    let sk = a.game_sketches.iter().find(|s| s.element == "theorem-4.1").unwrap();
    assert_eq!(sk.games, vec!["H0", "H1", "H2"]);
    assert!(sk.check.is_none());

    // Concepts are placed in the sources.
    let kzg = a.concepts.iter().find(|c| c.id == "kzg").unwrap();
    assert!(kzg.pages.is_empty());
    assert_eq!(kzg.places.len(), 1);
    assert!(text.lines().nth(kzg.places[0].line as usize - 1).unwrap().starts_with("Our signature relies"));
}

#[test]
fn from_the_compiled_pdf() {
    let kb = KnowledgeBase::load().unwrap();
    let bytes = std::fs::read(desk().join("paper.pdf")).unwrap();
    let text = extract(&bytes).expect("text extraction works");
    let a = analyze(&kb, &text, &paper_id(&bytes));
    assert_eq!(a.source, "pdf");
    assert_eq!(a.pages, 3);
    let ids: Vec<&str> = a.elements.iter().map(|e| e.element.id.as_str()).collect();
    for id in [
        "definition-2.1",
        "definition-2.2",
        "definition-2.3",
        "lemma-2.4",
        "construction-3.1",
        "theorem-3.2",
        "theorem-3.3",
        "theorem-4.1",
    ] {
        assert!(ids.contains(&id), "missing {id} in {ids:?}");
    }
    let bad = a.claims.iter().find(|c| c.claim.element == "theorem-4.1").expect("claim of theorem 4.1");
    assert!(bad.checks.iter().any(|c| c.status == CheckStatus::Separated));
    assert!(a.elements.iter().find(|e| e.element.id == "theorem-3.2").unwrap().element.proof.is_some());
    assert_eq!(text.method, kurt_paper::extract::OWN);

    // The title as typeset, both authors, the numbered sections, and the
    // scripts of the mathematics.
    assert_eq!(a.title, "Commitments from Pseudorandomness, and a Suspicious Encryption Scheme");
    assert_eq!(a.authors, vec!["Ada Example", "Bertrand Placeholder"]);
    let numbered: Vec<&str> = a.sections.iter().filter(|s| !s.number.is_empty()).map(|s| s.number.as_str()).collect();
    assert_eq!(numbered, vec!["1", "2", "3", "4", "5"]);
    let naor = a.elements.iter().find(|e| e.element.id == "theorem-3.2").unwrap();
    assert!(naor.element.statement.contains("2^{-n}"), "{}", naor.element.statement);
    assert!(naor.element.statement.contains("Adv^{prg}_G(D_1)"), "{}", naor.element.statement);
    // The hops are read from the PDF as well as from the sources.
    let sk = a.game_sketches.iter().find(|s| s.element == "theorem-3.2").expect("games of theorem 3.2");
    assert_eq!((sk.hops_read, sk.hops), (3, 3), "{}", sk.draft);
    assert_eq!(sk.check.as_ref().and_then(|c| c.claim_holds), Some(true));
}

/// The same paper in the style of IEEE's proceedings, in two columns, with
/// Roman numerals, and distilled by Ghostscript.
#[test]
fn set_in_two_columns() {
    let kb = KnowledgeBase::load().unwrap();
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/two-columns.pdf");
    let text = extract(&std::fs::read(file).unwrap()).unwrap();
    assert_eq!(text.method, kurt_paper::extract::OWN);
    let a = analyze(&kb, &text, "two-columns");
    assert_eq!(a.title, "Commitments from Pseudorandomness, and a Suspicious Encryption Scheme");
    assert!(a.abstract_text.starts_with("This synthetic paper exercises Kurt."), "{}", a.abstract_text);
    assert!(a.abstract_text.ends_with("separation."), "{}", a.abstract_text);
    let sections: Vec<&str> = a.sections.iter().map(|s| s.number.as_str()).collect();
    assert_eq!(sections[..5], ["I", "II", "III", "IV", "V"]);
    let element = |id: &str| &a.elements.iter().find(|e| e.element.id == id).unwrap().element;
    assert_eq!(a.elements.len(), 8);
    let naor = element("theorem-iii.2");
    assert_eq!(naor.heading(), "Theorem III.2");
    assert_eq!(element("definition-ii.1").heading(), "Definition II.1 (One-way function)");
    assert!(naor.statement.contains("Adv^{prg}_G(D_1)"), "{}", naor.statement);
    let proof = naor.proof.as_ref().unwrap();
    assert!(proof.qed && !proof.sketch && naor.refs.contains(&"definition-ii.2".to_string()), "{naor:?}");
    // The outline of the application goes by this.
    let section = |n: &str| a.sections.iter().find(|s| s.number == n).unwrap().order;
    assert!(section("II") < element("lemma-ii.4").order && element("lemma-ii.4").order < section("III"));
    let sk = a.game_sketches.iter().find(|s| s.element == "theorem-iii.2").unwrap();
    assert_eq!((sk.hops_read, sk.hops), (3, 3), "{}", sk.draft);
}
