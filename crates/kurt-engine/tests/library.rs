//! The library end to end: a stand-in for SNARK Express over HTTP, the sync,
//! and what the interface does with the papers.

#![allow(clippy::unwrap_used)]

#[path = "../../kurt-corpus/tests/support/site.rs"]
mod site;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use site::Site;
use tower::ServiceExt;

struct App {
    router: axum::Router,
    site: Arc<Mutex<Site>>,
    origin: String,
    desk: std::path::PathBuf,
    _dir: tempfile::TempDir,
}

fn app() -> App {
    app_in(tempfile::tempdir().unwrap())
}

/// The engine over a data directory that may hold something already.
fn app_in(dir: tempfile::TempDir) -> App {
    let site = Arc::new(Mutex::new(Site::demo()));
    let mut config = kurt_engine::Config::new(dir.path().to_path_buf());
    let origin = site::serve(site.clone());
    config.snark_express_api = Some(origin.clone());
    config.fetch_timeout = Duration::from_secs(5);
    let desk = config.workspace.clone();
    let state = kurt_engine::load_state(config).unwrap();
    App { router: kurt_engine::router(Arc::new(state)), site, origin, desk, _dir: dir }
}

impl App {
    async fn call(&self, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        self.send(method, uri, body.map(|b| Body::from(b.to_string())).unwrap_or_else(Body::empty)).await
    }

    async fn send(&self, method: &str, uri: &str, body: Body) -> (StatusCode, Value) {
        let req = Request::builder().method(method).uri(uri).header("content-type", "application/json");
        let req = req.body(body).unwrap();
        let res = self.router.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    async fn get(&self, uri: &str) -> Value {
        let (s, v) = self.call("GET", uri, None).await;
        assert_eq!(s, StatusCode::OK, "{uri}: {v}");
        v
    }

    async fn post(&self, uri: &str, body: Value) -> Value {
        let (s, v) = self.call("POST", uri, Some(body)).await;
        assert_eq!(s, StatusCode::OK, "{uri}: {v}");
        v
    }
}

#[tokio::test]
async fn the_library_follows_snark_express() {
    let app = app();
    let v = app.post("/api/corpus/sync", json!({ "max_age": 21600 })).await;
    assert_eq!(v["merge"], json!({ "added": 5, "updated": 1, "removed": 0 }), "{v}");
    assert_eq!((v["received"].as_u64(), v["problem"].as_str()), (Some(6), None));
    // Nothing is due any more; asked for by hand, it is done all the same.
    let v = app.post("/api/corpus/sync", json!({ "max_age": 21600 })).await;
    assert_eq!(v["skipped"], true);
    app.site.lock().unwrap().row(20)["title"] = json!("A hash-based argument, renamed");
    let v = app.post("/api/corpus/sync", json!({})).await;
    // The paper, and the one that breaks it, which calls it by its title.
    assert_eq!(v["merge"], json!({ "added": 0, "updated": 2, "removed": 0 }), "{v}");

    let v = app.get("/api/corpus/stats").await;
    assert_eq!(v["from_site"], 6);
    assert!(v["last_good"].is_string());

    let v = app.get("/api/corpus/search?tag=lattice&facets=true&limit=10").await;
    assert_eq!(v["total"], 2);
    assert!(v["facets"]["venues"].as_array().unwrap().iter().any(|x| x["name"] == "CRYPTO 2025"));
    let v = app.get("/api/corpus/search?show=broken&sort=hot").await;
    assert_eq!((v["total"].as_u64(), v["hits"][0]["paper"]["standing"].as_str()), (Some(1), Some("broken")));
    let v = app.get("/api/corpus/open").await;
    assert_eq!((v["broken"].as_array().unwrap().len(), v["concerns"].as_array().unwrap().len()), (1, 1));
    assert_eq!(v["concerns"][0]["paper"]["id"], "eprint:2024/9001");
    assert_eq!(v["concerns"][0]["concern"]["anchor"], "§3.1");
    let v = app.get("/api/corpus/resolve?id=https://news.snark.express/paper/12").await;
    assert_eq!(v["id"], "eprint:2023/573");

    let v = app.get("/api/corpus/paper?id=eprint:2024/9001").await;
    assert_eq!(v["paper"]["relations"][0]["other_id"], "eprint:2025/9002");
    assert_eq!(v["page"], "https://news.snark.express/paper/20");
    assert_eq!(v["concerns"][0]["anchor"], "§3.1");
    assert_eq!(v["tags"][0], json!({ "name": "snark", "label": "Succinct non-interactive argument of knowledge" }));
    assert_eq!(v["cite"]["key"], "example2024hash");

    // The discussion is read when it is opened, and kept.
    let v = app.get("/api/corpus/comments?id=eprint:2023/573").await;
    assert_eq!(v["comments"][0]["replies"][0]["by"], "ada");
    app.site.lock().unwrap().failing.push(("/api/papers/12/comments".into(), 500));
    let v = app.get("/api/corpus/comments?id=eprint:2023/573").await;
    assert_eq!(v["comments"][0]["by"], "blaise");
    assert!(v["error"].is_string() && v["read_at"].is_string());
    app.site.lock().unwrap().failing.push(("/api/papers/20/comments".into(), 500));
    let (s, _) = app.call("GET", "/api/corpus/comments?id=eprint:2024/9001", None).await;
    assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn papers_are_shown_with_their_files_and_formulas() {
    // A paper downloaded into the folder before.
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("desk/papers/a.pdf");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, b"%PDF-1.5").unwrap();
    let known = json!([{ "id": "eprint:2024/9001", "digest": "", "size": 8, "file": file }]);
    std::fs::write(dir.path().join("downloads.json"), known.to_string()).unwrap();
    let app = app_in(dir);
    {
        let mut site = app.site.lock().unwrap();
        site.row(20)["title"] = json!("A sum over $\\mathbb{F}_p$");
        site.row(20)["abstract"] = json!("Folding costs $O(\\log n)$, 5\\% of the work.");
    }
    app.post("/api/corpus/sync", json!({})).await;
    let v = app.get("/api/corpus/search?q=folding&show=here&facets=true").await;
    assert_eq!((v["total"].as_u64(), v["hits"][0]["file"].as_str()), (Some(1), Some("papers/a.pdf")), "{v}");
    assert_eq!(v["facets"]["show"][0], json!({ "id": "here", "name": "In this folder", "count": 1 }));
    assert_eq!(v["hits"][0]["paper"]["title"], "A sum over 𝔽_p");
    assert_eq!(v["hits"][0]["snippet"], "Folding costs O(log n), 5% of the work.");
    let v = app.get("/api/corpus/paper?id=eprint:2024/9001").await;
    assert_eq!((v["file"].as_str(), v["paper"]["title"].as_str()), (Some("papers/a.pdf"), Some("A sum over 𝔽_p")));
    assert!(v["cite"]["bibtex"].as_str().unwrap().contains("$\\mathbb{F}_p$"), "{}", v["cite"]);

    // What the `kurt` command changes meanwhile is taken in, not written over.
    let path = app._dir.path().join("corpus.json");
    let mut other: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let papers = other["papers"].as_array_mut().unwrap();
    papers.push(json!({ "id": "title:abc", "title": "Imported by hand", "sources": ["upload"] }));
    std::fs::write(&path, other.to_string()).unwrap();
    assert_eq!(app.post("/api/corpus/sync", json!({ "max_age": 21600 })).await["skipped"], true);
    let v = app.get("/api/corpus/search?q=imported").await;
    assert_eq!(v["hits"][0]["paper"]["title"], "Imported by hand", "{v}");
    app.post("/api/corpus/sync", json!({})).await;
    assert_eq!(app.get("/api/corpus/search?q=imported").await["total"], 1);
}

/// Whatever happened to the file of the library, Kurt opens, and the papers
/// come back.
#[tokio::test]
async fn a_damaged_library_is_put_aside() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("corpus.json"), "{\"papers\": [{\"id\": \"epr").unwrap();
    let app = app_in(dir);
    let seeds = app.get("/api/corpus/search").await["total"].as_u64().unwrap();
    assert!(seeds > 100);
    assert_eq!(app.post("/api/corpus/sync", json!({ "max_age": 21600 })).await["merge"]["added"], 5);
    let there = |name: &str| std::fs::read_to_string(app._dir.path().join(name)).unwrap();
    assert!(there("corpus.json").contains("HyperNova"));
    assert!(there("corpus-unreadable.json").ends_with("\"epr"));
}

/// A site that answers with a page: the application shows it to the person
/// who asked, and what they get there is kept like any other download.
#[tokio::test]
async fn papers_that_only_a_person_gets() {
    let app = app();
    app.post("/api/corpus/sync", json!({})).await;
    let page = format!("{}/api/papers", app.origin);
    let (s, v) = app.call("POST", "/api/fs/fetch", Some(json!({ "url": page }))).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!((v["browser"].as_str(), v["why"].as_str()), (Some(page.as_str()), Some("not_pdf")), "{v}");
    // A file that is not there is not in a browser either.
    let gone = format!("{}/gone.pdf", app.origin);
    let (s, v) = app.call("POST", "/api/fs/fetch", Some(json!({ "url": gone }))).await;
    assert_eq!((s, v["browser"].as_str()), (StatusCode::BAD_REQUEST, None), "{v}");

    let uri = "/api/fs/received?url=https://eprint.iacr.org/2024/9001.pdf&corpus_id=eprint:2024/9001";
    let (s, _) = app.send("POST", uri, Body::from("<html>")).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, v) = app.send("POST", uri, Body::from("%PDF-1.5 pages")).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let name = "papers/A hash-based argument with an invented weakness.pdf";
    assert_eq!((v["path"].as_str(), v["existing"].as_bool()), (Some(name), Some(false)));
    assert_eq!(std::fs::read(app.desk.join(name)).unwrap(), b"%PDF-1.5 pages");
    let v = app.get("/api/corpus/search?show=here").await;
    assert_eq!((v["total"].as_u64(), v["hits"][0]["file"].as_str()), (Some(1), Some(name)), "{v}");
    // The next time, it is there.
    let v = app.post("/api/fs/fetch", json!({ "corpus_id": "eprint:2024/9001" })).await;
    assert_eq!((v["path"].as_str(), v["existing"].as_bool()), (Some(name), Some(true)));
    // A paper that the library does not know goes by the title it bears, or
    // by its number.
    let uri = "/api/fs/received?url=https://eprint.iacr.org/2016/9260.pdf";
    let (_, v) = app.send("POST", uri, Body::from("%PDF-1.4")).await;
    assert_eq!(v["path"], "papers/ePrint 2016-9260.pdf");
    let pdf = include_bytes!("../../../examples/desk/paper.pdf");
    let (_, v) = app.send("POST", uri, Body::from(pdf.as_slice())).await;
    assert_eq!(v["path"], "papers/Commitments from Pseudorandomness and a Suspicious Encryption.pdf");
}

#[tokio::test]
async fn papers_are_cited_in_the_document() {
    let app = app();
    app.post("/api/corpus/sync", json!({})).await;
    let write = |name: &str, text: &str| {
        let p = app.desk.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    let read = |name: &str| std::fs::read_to_string(app.desk.join(name)).unwrap();
    let body = "\\documentclass{article}\n\\begin{document}\nHello.\n\\end{document}\n";

    // With a bibliography: the entry is added once, cited under its key.
    write("a/main.tex", &body.replace("\\end{doc", "\\bibliography{local}\n\\end{doc"));
    write("a/local.bib", "@misc{x, title={X}}\n\n\n");
    let ask = json!({ "id": "eprint:2023/573", "path": "a/main.tex" });
    let v = app.post("/api/corpus/cite", ask.clone()).await;
    assert_eq!((v["command"].as_str(), v["added"].as_bool()), (Some("\\cite{KS23}"), Some(true)), "{v}");
    assert_eq!(v["inserts"], json!([]));
    let bib = read("a/local.bib");
    assert!(bib.starts_with("@misc{x, title={X}}\n\n@misc{KS23,\n"), "{bib}");
    let v = app.post("/api/corpus/cite", ask).await;
    assert_eq!((v["key"].as_str(), v["added"].as_bool()), (Some("KS23"), Some(false)));
    assert_eq!(read("a/local.bib"), bib);
    // An old file takes the entry in its own encoding.
    std::fs::write(app.desk.join("a/local.bib"), b"@misc{x, title={G\xF6del}}\n").unwrap();
    app.post("/api/corpus/cite", json!({ "id": "eprint:2023/573", "path": "a/main.tex" })).await;
    let old = std::fs::read(app.desk.join("a/local.bib")).unwrap();
    assert!(old.starts_with(b"@misc{x, title={G\xF6del}}\n\n@misc{KS23,\n"));

    // Without one: the file, and the lines that bring it in.
    write("b.tex", body);
    let v = app.post("/api/corpus/cite", json!({ "id": "se:23", "path": "b.tex" })).await;
    assert_eq!(v["file"], "refs.bib");
    assert_eq!(v["inserts"][0]["line"], 4);
    assert_eq!(v["inserts"][0]["text"], "\\bibliographystyle{alpha}\n\\bibliography{refs}\n");
    assert!(read("refs.bib").starts_with("@inproceedings{example2023invented,"), "{}", read("refs.bib"));
    assert_eq!(read("b.tex"), body, "the document itself is the editor's");

    // Kept by hand, and seen in the editor before it is saved.
    let by_hand =
        body.replace("\\end{doc", "\\begin{thebibliography}{9}\n\\bibitem{z} Z.\n\\end{thebibliography}\n\\end{doc");
    let v = app.post("/api/corpus/cite", json!({ "id": "se:24", "path": "b.tex", "text": by_hand })).await;
    assert_eq!((v["file"].as_str(), v["inserts"][0]["line"].as_u64()), (None, Some(6)));
    assert_eq!(
        v["inserts"][0]["text"],
        "\\bibitem{example2022note}\nAda Example, Blaise Sample. A note kept on a home page. 2022. \\url{https://example.org/note}\n\n"
    );

    let (s, _) = app.call("POST", "/api/corpus/cite", Some(json!({ "id": "se:24", "path": "x.hop" }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

/// CryptoBib and the like: files that many documents share.
#[tokio::test]
async fn a_shared_bibliography_is_cited_from_and_not_added_to() {
    let app = app();
    app.post("/api/corpus/sync", json!({})).await;
    std::fs::create_dir_all(app.desk.join("p/cryptobib")).unwrap();
    let write = |name: &str, text: &str| std::fs::write(app.desk.join("p").join(name), text).unwrap();
    let read = |name: &str| std::fs::read_to_string(app.desk.join("p").join(name)).unwrap();
    let title = "HyperNova: Recursive arguments for customizable constraint systems";
    let mut crypto: String = (0..5000)
        .map(|i| format!("@misc{{EPRINT:Doe{i}, author={{Doe, Jo}}, title={{Paper {i}}}, year={}}}\n", 1990 + i % 30))
        .collect();
    crypto += &format!(
        "@misc{{EPRINT:KotSet23, title={{{title}}}, howpublished={{Cryptology ePrint Archive, Report 2023/573}}, year=2023}}\n"
    );
    crypto += &format!(
        "@inproceedings{{C:KotSet24, author={{Kothapalli, Abhiram and Setty, Srinath}}, title={{{title}}}, booktitle=crypto24, year=2024}}\n"
    );
    write("cryptobib/crypto.bib", &crypto);
    write("cryptobib/abbrev3.bib", "@string{crypto24 = \"CRYPTO 2024\"}\n");
    let tex = "\\documentclass{article}\n\\begin{document}\nHello \\cite{EPRINT:Doe7,EPRINT:Doe3}.\n\\bibliographystyle{alpha}\n\\bibliography{cryptobib/abbrev3,cryptobib/crypto}\n\\end{document}\n";
    write("x.tex", tex);
    // When there is nothing but a collection, and it has the name a file of
    // the document's own would have, it takes the entry and stays named once.
    write("refs.bib", &crypto);
    write("only.tex", "\\begin{document}\n\\bibliography{refs}\n\\end{document}\n");
    let v = app.post("/api/corpus/cite", json!({ "id": "se:23", "path": "p/only.tex" })).await;
    assert_eq!((v["added"].as_bool(), v["inserts"].as_array().map(Vec::len)), (Some(true), Some(0)), "{v}");
    std::fs::remove_file(app.desk.join("p/refs.bib")).unwrap();
    std::fs::remove_file(app.desk.join("p/only.tex")).unwrap();

    // What is there is cited as it is, the published version of it.
    let v = app.post("/api/corpus/cite", json!({ "id": "eprint:2023/573", "path": "p/x.tex" })).await;
    assert_eq!((v["key"].as_str(), v["added"].as_bool()), (Some("C:KotSet24"), Some(false)), "{v}");
    assert_eq!(v["file"], "p/cryptobib/crypto.bib");
    // What is not goes into a file of the document's own.
    let ask = json!({ "id": "se:23", "path": "p/x.tex" });
    let v = app.post("/api/corpus/cite", ask.clone()).await;
    assert_eq!((v["file"].as_str(), v["added"].as_bool()), (Some("p/refs.bib"), Some(true)), "{v}");
    let insert = json!([{ "file": "p/x.tex", "line": 5, "column": 48, "text": ",refs" }]);
    assert_eq!(v["inserts"], insert);
    assert_eq!(read("cryptobib/crypto.bib"), crypto);
    let own = read("refs.bib");
    // Asked again before the document is saved, the entry stays one.
    let v = app.post("/api/corpus/cite", ask.clone()).await;
    assert_eq!((v["added"].as_bool(), &v["inserts"], read("refs.bib")), (Some(false), &insert, own.clone()), "{v}");
    let list = "\\bibliography{cryptobib/abbrev3,cryptobib/crypto";
    write("x.tex", &tex.replace(list, &format!("{list},refs")));
    let v = app.post("/api/corpus/cite", ask).await;
    assert_eq!((v["file"].as_str(), v["inserts"].as_array().map(Vec::len)), (Some("p/refs.bib"), Some(0)), "{v}");
    let v = app.post("/api/corpus/cite", json!({ "id": "se:24", "path": "p/x.tex" })).await;
    assert_eq!((v["file"].as_str(), v["added"].as_bool()), (Some("p/refs.bib"), Some(true)), "{v}");
    assert!(read("refs.bib").starts_with(own.trim_end()));

    // The analysis lists what is cited, and sends the keys when they change.
    let v = app.post("/api/tex/analyze", json!({ "path": "p/x.tex" })).await;
    let listed: Vec<&str> =
        v["tex"]["bibliography"].as_array().unwrap().iter().map(|b| b["label"].as_str().unwrap()).collect();
    assert_eq!(listed, ["Doe93", "Doe97"]);
    assert_eq!(v["tex"]["keys"].as_array().unwrap().len(), 5004);
    let version = &v["tex"]["keys_version"];
    let v = app.post("/api/tex/analyze", json!({ "path": "p/x.tex", "keys": version })).await;
    assert!(v["tex"].get("keys").is_none() && v["tex"]["keys_version"] == *version);
    write("refs.bib", "@misc{one, title={One}}");
    let v = app.post("/api/tex/analyze", json!({ "path": "p/x.tex", "keys": version })).await;
    assert_eq!(v["tex"]["keys"].as_array().unwrap().last().unwrap(), "one");

    // The works at hand, by any of their words.
    let find = async |q: &str| {
        let v = app.post("/api/tex/works", json!({ "path": "p/x.tex", "q": q, "limit": 3 })).await;
        let keys: Vec<String> =
            v["works"].as_array().unwrap().iter().map(|w| w["key"].as_str().unwrap().into()).collect();
        (keys, v["total"].as_u64().unwrap())
    };
    assert_eq!(find("hypernova setty").await, (vec!["C:KotSet24".into()], 1));
    assert_eq!(find("doe paper 4999").await, (vec!["EPRINT:Doe4999".into()], 1));
    let (keys, total) = find("jo doe").await;
    assert_eq!((keys[0].as_str(), keys[1].as_str(), total), ("EPRINT:Doe7", "EPRINT:Doe3", 5000), "cited ones first");
    assert_eq!(find("nothing of the kind").await.1, 0);
    let v = app.post("/api/tex/works", json!({ "path": "p/x.tex", "q": "KotSet24" })).await;
    assert_eq!(v["works"][0]["paper"]["id"], "eprint:2023/573", "{v}");
}

#[tokio::test]
async fn proofs_are_confronted_with_the_library() {
    let app = app();
    app.post("/api/corpus/sync", json!({})).await;
    let tex = "\\documentclass{article}\n\\newtheorem{lemma}{Lemma}\n\\newtheorem{theorem}{Theorem}\n\\begin{document}\n\\begin{lemma}\\label{l}The argument is sound.\\end{lemma}\n\\begin{proof}By \\cite{Ex24}.\\end{proof}\n\\begin{theorem}The system is sound.\\end{theorem}\n\\begin{proof}By Lemma~\\ref{l}, a prover that cheats is caught with the probability that the lemma states, and repeating the protocol makes this probability as close to one as we like, so that the system we have described is sound against every prover that runs in polynomial time.\\end{proof}\n\\begin{thebibliography}{9}\n\\bibitem{Ex24} Ada Example. A hash-based argument with an invented weakness. ePrint 2024/9001.\n\\bibitem{KS23} A. Kothapalli and S. Setty. HyperNova: Recursive arguments for customizable constraint systems. 2023.\n\\end{thebibliography}\n\\end{document}\n";
    std::fs::create_dir_all(&app.desk).unwrap();
    std::fs::write(app.desk.join("p.tex"), tex).unwrap();
    // Fresh and from memory, the analysis says the same.
    for _ in 0..2 {
        let v = app.post("/api/tex/analyze", json!({ "path": "p.tex" })).await;
        assert_eq!(v["cited"]["Ex24"]["standing"], "broken", "{}", v["cited"]);
        assert_eq!(v["cited"]["KS23"]["id"], "eprint:2023/573");
        let reading = &v["analysis"]["reading"];
        let note = &reading["notes"][0];
        assert_eq!((note["kind"].as_str(), note["element"].as_str()), (Some("reported"), Some("lemma-1")), "{reading}");
        assert!(note["text"].as_str().unwrap().contains("[Ex24], reported broken by "), "{note}");
        // The theorem rests on it through the lemma.
        assert_eq!(reading["statements"]["theorem-1"]["notes"][0]["kind"], "reported");
        assert_eq!(reading["statements"]["theorem-1"]["imports"], json!(["Ex24"]));
        assert_eq!(reading["notes"].as_array().unwrap().iter().filter(|n| n["kind"] == "reported").count(), 1);
    }
}
