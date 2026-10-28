//! End-to-end analysis of the synthetic paper in `examples/papers`.

use std::path::PathBuf;

use kurt_kb::{KnowledgeBase, Severity};
use kurt_paper::{CheckStatus, analyze, extract, paper_id};

fn toy() -> Vec<u8> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/papers/toy_paper.pdf");
    std::fs::read(p).expect("toy paper exists")
}

#[test]
fn analyses_the_toy_paper() {
    let kb = KnowledgeBase::load().unwrap();
    let bytes = toy();
    let text = extract(&bytes).expect("text extraction works");
    let a = analyze(&kb, &text, &paper_id(&bytes));
    assert_eq!(a.title, "Commitments, Zero Knowledge and a Suspicious Encryption Scheme");
    assert_eq!(a.authors, vec!["Ada Example", "Bertrand Placeholder"]);
    assert!(a.abstract_text.starts_with("This synthetic paper"));

    let ids: Vec<&str> = a.elements.iter().map(|e| e.element.id.as_str()).collect();
    for id in [
        "definition-1",
        "definition-2",
        "definition-3",
        "lemma-1",
        "construction-1",
        "theorem-1",
        "theorem-2",
        "theorem-3",
    ] {
        assert!(ids.contains(&id), "missing {id} in {ids:?}");
    }
    assert_eq!(ids.len(), 8, "unexpected elements: {ids:?}");

    // Theorem 3 contradicts Impagliazzo-Rudich.
    let t3 = a.claims.iter().find(|c| c.claim.element == "theorem-3").expect("claim for theorem 3");
    assert_eq!(t3.claim.assumptions, vec!["owf"]);
    assert!(t3.claim.achieves.contains(&"pke".to_string()));
    assert_eq!(t3.claim.black_box, Some(true));
    let check = t3.checks.iter().find(|c| c.target == "pke").expect("check");
    assert_eq!(check.status, CheckStatus::Separated);
    assert_eq!(check.severity, Severity::Critical);
    assert!(check.proof.as_ref().unwrap().verified);

    // Theorem 1 is consistent with known results.
    let t1 = a.claims.iter().find(|c| c.claim.element == "theorem-1").expect("claim for theorem 1");
    assert!(t1.checks.iter().any(|c| c.status == CheckStatus::Known));

    let keys: Vec<&str> = a.advice.iter().map(|x| x.key.as_str()).collect();
    for k in ["bb_conflict", "rom_uninstantiable", "forking_loss", "shor", "pq_alternative", "guessing_loss"] {
        assert!(keys.contains(&k), "missing advice {k} in {keys:?}");
    }
    assert!(a.advice.iter().all(|x| x.proof.verified));
    assert_eq!(a.advice[0].severity, Severity::Critical);

    let edge = |f: &str, t: &str| a.graph.edges.iter().any(|e| e.from == f && e.to == t);
    assert!(edge("lemma-1", "theorem-1"));
    assert!(edge("definition-2", "theorem-1"));
    assert!(edge("theorem-1", "theorem-3"));

    let sk = a.game_sketches.iter().find(|s| s.element == "theorem-1").expect("game sketch");
    assert_eq!(sk.games, vec!["G0", "G1", "G2"]);
    kurt_games::check_source(&sk.draft).expect("draft parses and chains");
    assert!(a.directions.iter().any(|d| d.kind == "open_question"));
}
