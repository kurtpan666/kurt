//! The example paper in `examples/desk`, read end to end; with a TeX engine
//! installed it is also compiled and SyncTeX is exercised.

use std::path::PathBuf;
use std::time::Duration;

use kurt_tex::{Severity, engine, parse, synctex};

fn desk() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/desk")
}

fn load(path: &str) -> Option<String> {
    std::fs::read_to_string(desk().join(path)).ok()
}

#[test]
fn structure_of_the_example() {
    let text = load("paper.tex").unwrap();
    let doc = parse("paper.tex", &text, &load);
    assert_eq!(doc.title, "Commitments from Pseudorandomness, and a Suspicious Encryption Scheme");
    assert_eq!(doc.authors, vec!["Ada Example", "Bertrand Placeholder"]);
    assert!(doc.abstract_text.starts_with("This synthetic paper exercises Kurt."));
    assert_eq!(doc.class.as_deref(), Some("article"));
    assert!(doc.has_document);
    assert!(doc.diagnostics.is_empty(), "{:?}", doc.diagnostics);

    let secs: Vec<(&str, &str)> = doc.sections.iter().map(|s| (s.number.as_str(), s.title.as_str())).collect();
    assert_eq!(
        secs,
        vec![
            ("1", "Introduction"),
            ("2", "Preliminaries"),
            ("3", "Naor's Commitment"),
            ("4", "A Suspicious Encryption Scheme"),
            ("5", "Outlook"),
        ]
    );
    assert_eq!(doc.sections[3].label.as_deref(), Some("sec:suspicious"));

    let ids: Vec<&str> = doc.statements.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(
        ids,
        vec![
            "definition-2.1",
            "definition-2.2",
            "definition-2.3",
            "lemma-2.4",
            "construction-3.1",
            "theorem-3.2",
            "theorem-3.3",
            "theorem-4.1"
        ]
    );
    let get = |id: &str| doc.statements.iter().find(|s| s.id == id).unwrap();

    let owf = get("definition-2.1");
    assert_eq!(owf.title.as_deref(), Some("One-way function"));
    assert_eq!(owf.label.as_deref(), Some("def:owf"));
    assert!(owf.text.contains("is one-way if for every PPT adversary A"), "{}", owf.text);
    assert!(owf.text.contains("≤ negl(n)"), "{}", owf.text);
    assert!(owf.proof.is_none());

    let prg = get("definition-2.2");
    assert!(prg.text.contains("Adv^prg_G(D)"), "{}", prg.text);

    let lemma = get("lemma-2.4");
    assert_eq!(lemma.heading(), "Lemma 2.4");
    assert_eq!(lemma.text, "If one-way functions exist, then pseudorandom generators with stretch ℓ(n) = 3n exist.");
    let proof = lemma.proof.as_ref().unwrap();
    assert_eq!(proof.refs, vec!["definition-2.2"]);
    assert_eq!(proof.cites, vec!["HILL99"]);
    assert!(
        proof.text.starts_with(
            "By [HILL99] a one-way function yields a pseudorandom generator in the sense of Definition 2.2"
        )
    );

    let naor = get("theorem-3.2");
    assert_eq!(naor.refs, vec!["construction-3.1"]);
    assert!(
        naor.text.starts_with(
            "Assuming the existence of pseudorandom generators, Construction 3.1 is a statistically binding"
        )
    );
    let proof = naor.proof.as_ref().unwrap();
    assert_eq!(proof.refs, vec!["lemma-2.4", "definition-2.2"]);
    assert!(proof.text.contains("Game G_0 is a commitment to b = 0"), "{}", proof.text);
    assert!(proof.text.contains("|Pr[G_0] - Pr[G_1]| ≤ Adv^prg_G(D_1)"), "{}", proof.text);
    assert!(!proof.sketch);
    assert!(naor.loc.line < proof.loc.line && proof.loc.end_line > proof.loc.line);

    let pke = get("theorem-4.1");
    assert_eq!(pke.section.as_deref(), Some("4"));
    assert!(pke.text.contains("fully black-box construction of public-key encryption"));
    let sketch = pke.proof.as_ref().unwrap();
    assert!(sketch.sketch);
    assert_eq!(sketch.refs, vec!["lemma-2.4", "theorem-3.2"]);

    // Labels and the equation number.
    let eq = doc.labels.iter().find(|l| l.name == "eq:prg").unwrap();
    assert_eq!((eq.kind.as_str(), eq.number.as_str(), eq.display().as_str()), ("equation", "1", "(1)"));
    let thm = doc.labels.iter().find(|l| l.name == "thm:pke").unwrap();
    assert_eq!(thm.display(), "Theorem 4.1");
    assert_eq!(thm.statement.as_deref(), Some("theorem-4.1"));

    // The bibliography comes from refs.bib.
    assert_eq!(doc.bib_files, vec!["refs.bib"]);
    assert_eq!(doc.cited, vec!["HILL99", "Nao91", "GMW91", "PS00"]);
    // Listed is what is cited, as the style `alpha` prints it; the rest of
    // the file is at hand.
    let listed: Vec<(&str, &str)> = doc.bibliography.iter().map(|b| (b.key.as_str(), b.label.as_str())).collect();
    assert_eq!(listed, [("GMW91", "GMW91"), ("HILL99", "HILL99"), ("Nao91", "Nao91"), ("PS00", "PS00")]);
    assert_eq!(doc.bibs[0].get("IR89").unwrap().year, "1989");
    assert!(doc.words > 400);
    assert!(doc.chunks.iter().any(|c| c.text.contains("Polynomial commitments such as KZG")));
}

#[test]
fn diagnostics_without_compiling() {
    let src = "\\documentclass{article}\n\\begin{document}\n\\begin{theorem}\\label{a}\nSee \\ref{b} and \\cite{k}.\n\\begin{proof}\nx}\n\\end{theorem}\n\\label{a}\n\\end{lemma}\n\\begin{thebibliography}{9}\\bibitem{z} Z.\\end{thebibliography}\n\\end{document}\n";
    let doc = parse("x.tex", src, &|_| None);
    let msgs: Vec<(u32, &str, Severity)> = doc.diagnostics.iter().map(|d| (d.loc.line, d.code, d.severity)).collect();
    assert_eq!(
        msgs,
        vec![
            (4, "ref", Severity::Warning),
            (4, "cite", Severity::Warning),
            (5, "env", Severity::Error),
            (6, "brace", Severity::Error),
            (8, "label", Severity::Warning),
            (9, "env", Severity::Error),
        ],
        "{:#?}",
        doc.diagnostics
    );
}

#[test]
fn bibliographies() {
    let bib = "@misc{b, author={Berta Bee}, title={B}, year=2002}\n@misc{a, author={Ada Ay}, title={A}, year=2001}\n\
               @misc{b, author={Berta Bee}, title={Once more}, year=2003}";
    let load = |p: &str| (p == "dir/refs.bib").then(|| bib.to_string());
    let list = |body: &str| {
        let doc = parse("dir/x.tex", &format!("\\usepackage[numbers]{{natbib}}\\begin{{document}}{body}"), &load);
        let missing = doc.diagnostics.iter().filter(|d| d.code == "cite").count();
        let items = doc.bibliography.iter().map(|b| format!("{}={} {}", b.key, b.label, b.text));
        (items.collect::<Vec<_>>().join(" "), missing)
    };
    let files = "\\bibliographystyle{plainnat}\\bibliography{refs}";
    assert_eq!(list(&format!("\\cite{{b}} {files}")), ("b=1 Berta Bee. B. 2002.".into(), 0));
    assert_eq!(list(&format!("\\cite{{b,a,x}} {files}")).0, "a=1 Ada Ay. A. 2001. b=2 Berta Bee. B. 2002.");
    assert_eq!(list(&format!("\\cite{{x}} {files}")), (String::new(), 1), "not one key is there");
    assert_eq!(list(&format!("\\nocite{{*}} {files}")).0, "a=1 Ada Ay. A. 2001. b=2 Berta Bee. B. 2002.");
    assert_eq!(list("\\cite{x} \\bibliography{lost}"), (String::new(), 0), "the file is not there");
    // Written out in the document: all of it, cited or not.
    let own = "\\cite{q}\\begin{thebibliography}{9}\\bibitem[Nao91]{n} Naor.\\bibitem{m} Micali.\
               \\bibitem[Bee et~al.(2002)Bee, Ay]{q} Q.\\end{thebibliography}";
    assert_eq!(list(own), ("n=Nao91 Naor. m=2 Micali. q=Bee et al., 2002 Q.".into(), 0));
}

#[test]
fn inputs_are_followed() {
    let files = [
        (
            "paper/main.tex",
            "\\documentclass{article}\\input{macros}\n\\begin{document}\n\\section{One}\n\\input{sec/two}\nafter\n\\end{document}",
        ),
        ("paper/macros.tex", "\\newcommand{\\owf}{one-way function}\n\\newtheorem{thm}{Theorem}"),
        (
            "paper/sec/two.tex",
            "\\section{Two}\\label{s2}\n\\begin{thm}\\label{t}\nEvery \\owf{} is hard.\n\\end{thm}\n",
        ),
    ];
    let load = |p: &str| files.iter().find(|(n, _)| *n == p).map(|(_, t)| t.to_string());
    let doc = parse("paper/main.tex", files[0].1, &load);
    assert_eq!(doc.files, vec!["paper/main.tex", "paper/macros.tex", "paper/sec/two.tex"]);
    let s = &doc.statements[0];
    assert_eq!((s.loc.file, s.loc.line, s.loc.end_line), (2, 2, 4));
    assert_eq!(s.text, "Every one-way function is hard.");
    assert_eq!(doc.sections[1].loc.file, 2);
    assert_eq!(doc.sections[1].label.as_deref(), Some("s2"));
    // A section file opened on its own finds its root.
    let list = |dir: &str| {
        files.iter().filter(|(n, _)| kurt_tex::doc::dir_of(n) == dir).map(|(n, _)| n.to_string()).collect::<Vec<_>>()
    };
    assert_eq!(kurt_tex::find_root("paper/sec/two.tex", files[2].1, &list, &load), "paper/main.tex");
    assert_eq!(kurt_tex::find_root("paper/main.tex", files[0].1, &list, &load), "paper/main.tex");
}

#[test]
fn compiles_and_syncs_when_tex_is_installed() {
    if engine::detect().is_empty() {
        eprintln!("no TeX engine installed; skipping");
        return;
    }
    let out = tempfile::tempdir().unwrap();
    let root = desk().canonicalize().unwrap().join("paper.tex");
    let r = engine::compile(&root, out.path(), Duration::from_secs(120)).unwrap();
    assert!(r.ok, "{:#?}", r.log);
    assert_eq!(r.log.errors, 0, "{:#?}", r.log.items);
    assert_eq!(r.log.pages, Some(3));
    let pdf = r.pdf.unwrap();
    assert!(pdf.is_file());
    // The sources stay clean.
    assert!(!desk().join("paper.aux").exists());

    if r.synctex && synctex::available() {
        let spots = synctex::forward(&pdf, &root, 100, 0);
        assert!(!spots.is_empty());
        assert_eq!(spots[0].page, 2);
        let back = synctex::inverse(&pdf, spots[0].page, spots[0].x, spots[0].y).unwrap();
        assert!(back.file.ends_with("paper.tex"));
        assert!((back.line as i64 - 100).abs() <= 3, "{back:?}");
    }

    // A broken document reports where.
    let dir = tempfile::tempdir().unwrap();
    let bad = dir.path().join("bad.tex");
    std::fs::write(
        &bad,
        "\\documentclass{article}\n\\begin{document}\nHello \\undefinedmacro world.\n\\end{document}\n",
    )
    .unwrap();
    let r = engine::compile(&bad, &dir.path().join("out"), Duration::from_secs(60)).unwrap();
    assert_eq!(r.log.errors, 1, "{:#?}", r.log.items);
    assert_eq!(r.log.items[0].line, Some(3));
    assert_eq!(r.log.items[0].message, "Undefined control sequence \\undefinedmacro");
    assert_eq!(r.log.items[0].file.as_deref(), Some("bad.tex"));
}
