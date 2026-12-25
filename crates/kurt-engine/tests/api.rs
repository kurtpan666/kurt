//! The API end to end through the router (no socket, no network).

#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

fn app() -> (axum::Router, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let state = kurt_engine::load_state(kurt_engine::Config::new(dir.path().to_path_buf())).unwrap();
    (kurt_engine::router(Arc::new(state)), dir)
}

async fn send(app: &axum::Router, req: Request<Body>) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
    let res = app.clone().oneshot(req).await.unwrap();
    let (status, headers) = (res.status(), res.headers().clone());
    (status, headers, res.into_body().collect().await.unwrap().to_bytes().to_vec())
}

async fn call(app: &axum::Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri);
    if method != "GET" {
        req = req.header("content-type", "application/json");
    }
    let req = req.body(body.map(|b| Body::from(b.to_string())).unwrap_or_else(Body::empty)).unwrap();
    let (status, _, bytes) = send(app, req).await;
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn put(app: &axum::Router, uri: &str, body: &str) -> (StatusCode, Value) {
    let req = Request::put(uri).body(Body::from(body.to_string())).unwrap();
    let (status, _, bytes) = send(app, req).await;
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

#[tokio::test]
async fn answers_are_checked() {
    let (app, _dir) = app();
    let (s, v) = call(&app, "GET", "/api/status", None).await;
    assert_eq!(s, StatusCode::OK);
    assert!(v["kb"]["concepts"].as_u64().unwrap() > 200);
    assert_eq!(v["workspace"]["name"], "desk");

    let (s, v) = call(
        &app,
        "POST",
        "/api/ask",
        Some(json!({ "question": "Does iO plus one-way functions give public-key encryption?" })),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["query"], "holds(pke)");
    let proof = &v["response"]["answers"][0]["proofs"][0];
    assert_eq!(proof["verified"], true);
    assert!(!proof["steps"].as_array().unwrap().is_empty());

    // What the answer rests on: here every hypothesis is needed.
    let ask = json!({ "goal": proof["goal"], "hypotheses": v["hypotheses"] });
    let (s, e) = call(&app, "POST", "/api/ask/evidence", Some(ask)).await;
    assert_eq!(s, StatusCode::OK, "{e}");
    let e = &e["evidence"];
    assert_eq!(e["hypotheses"].as_array().unwrap().len(), 2);
    assert!(e["hypotheses"].as_array().unwrap().iter().all(|h| h["needed"] == true), "{e}");
    assert!(!e["results"].as_array().unwrap().is_empty());
    let (s, _) = call(&app, "POST", "/api/ask/evidence", Some(json!({ "goal": "implies(owf, X)" }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = call(&app, "POST", "/api/ask/evidence", Some(json!({ "goal": "holds(pke)" }))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // No, by a proof of the opposite; not known, and what would settle it.
    let ask = |q: &str| json!({ "question": q });
    let (_, no) = call(&app, "POST", "/api/ask", Some(ask("Is Groth16 post-quantum?"))).await;
    assert_eq!(no["response"]["decision"], "no", "{no}");
    assert_eq!(no["response"]["around"]["against"][0]["verified"], true);
    let (_, open) = call(&app, "POST", "/api/ask", Some(ask("Is P = NP?"))).await;
    assert_eq!(open["response"]["decision"], "open", "{open}");
    assert_eq!(open["response"]["around"]["open"][0]["id"], "p_vs_np");
    let goal = json!({ "goal": open["response"]["around"]["goal"], "hypotheses": [] });
    let (s, settle) = call(&app, "POST", "/api/ask/settle", Some(goal)).await;
    assert_eq!(s, StatusCode::OK, "{settle}");
    assert!(settle["settles"].as_array().unwrap().iter().any(|s| s["atom"] == "holds(owf)"), "{settle}");
    // Yes, and by which assumption; from a weaker one it is not known.
    let (_, yes) = call(&app, "POST", "/api/ask", Some(ask("Assuming DDH, is ElGamal IND-CPA secure?"))).await;
    assert_eq!(yes["response"]["decision"], "yes", "{yes}");
    assert_eq!(yes["response"]["around"]["sides"][0]["items"][0]["id"], "ddh", "{yes}");
    let (_, less) = call(&app, "POST", "/api/ask", Some(ask("Assuming CDH, is ElGamal IND-CPA secure?"))).await;
    assert_eq!(less["response"]["decision"], "open", "{less}");
    assert_eq!(less["response"]["around"]["sides"][0]["items"][0]["id"], "ddh", "{less}");
    let (_, what_if) = call(&app, "POST", "/api/ask", Some(ask("What if P = NP?"))).await;
    assert!(what_if["response"].is_null());
    assert_eq!(what_if["assumed"][0]["text"], "NP ⊆ P");
    assert_eq!(what_if["scenario"]["equal"][0][0]["name"], "P");
    assert!(!what_if["scenario"]["fall"].as_array().unwrap().is_empty());
    assert_eq!(what_if["scenario"]["apart"][0]["name"], "NP ≠ EXP");
    // What it cannot read leads to the papers and concepts it does know of.
    let (_, unread) = call(&app, "POST", "/api/ask", Some(ask("Is DDH hard in the generic group model?"))).await;
    assert!(unread["response"].is_null() && unread["scenario"].is_null(), "{unread}");
    assert_eq!(unread["named"].as_array().unwrap().len(), 2, "{unread}");
    assert_eq!(unread["papers"][0]["paper"]["id"], "kb:Mau05", "{unread}");
    let (_, unread) = call(&app, "POST", "/api/ask", Some(ask("What is the weather like?"))).await;
    assert!(unread["papers"].as_array().unwrap().is_empty(), "{unread}");

    // The certificate exports and re-checks.
    let cert = proof["certificate"].clone();
    let (s, v) = call(&app, "POST", "/api/proof/check", Some(json!({ "certificate": cert }))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["verified"], true);
    let (s, v) = call(&app, "POST", "/api/proof/export", Some(json!({ "certificate": cert, "target": "lean" }))).await;
    assert_eq!(s, StatusCode::OK);
    assert!(v["text"].as_str().unwrap().contains("theorem"));

    // Games and protocols report source errors with a line.
    let (s, v) = call(&app, "POST", "/api/games/check", Some(json!({ "source": "proof x {\n  nonsense\n}" }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(v["line"].as_u64().is_some());
    let (s, v) = call(
        &app,
        "POST",
        "/api/protocols/compile",
        Some(json!({ "source": include_str!("../../../examples/protocols/needham_schroeder_lowe.anb") })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert!(v["models"]["proverif"].as_str().unwrap().contains("Mallory"));

    // One search over concepts and the corpus (seeded from the bibliography).
    let (s, v) = call(&app, "GET", "/api/search?q=one-way", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["concepts"][0]["id"], "owf");
    assert!(!v["papers"].as_array().unwrap().is_empty());
    let (s, v) = call(&app, "GET", "/api/search?q=OWF", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["concepts"][0]["id"], "owf");

    // The interface can recognise concepts on its own.
    let (s, v) = call(&app, "GET", "/api/kb/lexicon", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["folded"]["one-way functions"], "owf");
    assert_eq!(v["exact"]["PRG"], "prg");
    assert_eq!(v["concepts"]["owf"]["name"], "One-way function");
}

#[tokio::test]
async fn the_workspace_is_a_folder() {
    let (app, dir) = app();
    let desk = dir.path().join("desk");

    // The example lands in the folder as ordinary files.
    let (s, v) = call(&app, "POST", "/api/fs/example", Some(json!({}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["open"], "kurt-example/paper.tex");
    assert!(desk.join("kurt-example/paper.tex").is_file());

    let (s, v) = call(&app, "GET", "/api/fs/list", None).await;
    assert_eq!(s, StatusCode::OK);
    let paths: Vec<&str> = v["entries"].as_array().unwrap().iter().map(|e| e["path"].as_str().unwrap()).collect();
    assert_eq!(
        paths,
        vec![
            "kurt-example",
            "kurt-example/handshake.anb",
            "kurt-example/hiding.hop",
            "kurt-example/paper.pdf",
            "kurt-example/paper.tex",
            "kurt-example/refs.bib"
        ]
    );

    // Read, write with a version, and refuse a write over a newer file.
    let req = Request::get("/api/fs/read?path=kurt-example/hiding.hop").body(Body::empty()).unwrap();
    let (s, headers, bytes) = send(&app, req).await;
    assert_eq!(s, StatusCode::OK);
    let version = headers["x-kurt-version"].to_str().unwrap().to_string();
    assert!(String::from_utf8(bytes).unwrap().contains("proof naor_hiding"));
    let (s, v) = put(&app, &format!("/api/fs/write?path=kurt-example/hiding.hop&base={version}"), "# changed\n").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(std::fs::read_to_string(desk.join("kurt-example/hiding.hop")).unwrap(), "# changed\n");
    let (s, v) = put(&app, &format!("/api/fs/write?path=kurt-example/hiding.hop&base={version}"), "# stale\n").await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert!(v["version"].is_string());
    assert_eq!(std::fs::read_to_string(desk.join("kurt-example/hiding.hop")).unwrap(), "# changed\n");

    // Paths cannot leave the folder.
    let (s, _) = put(&app, "/api/fs/write?path=../escape.txt", "x").await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(!dir.path().join("escape.txt").exists());
    let (s, _) = call(&app, "GET", "/api/fs/read?path=..%2F..%2Fetc%2Fpasswd", None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    // New files start from a template; names never collide; removal goes
    // to the trash.
    let (s, v) = call(&app, "POST", "/api/fs/create", Some(json!({ "path": "notes/elgamal.hop" }))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(std::fs::read_to_string(desk.join("notes/elgamal.hop")).unwrap().contains("proof elgamal {"));
    let (s, _) = call(&app, "POST", "/api/fs/create", Some(json!({ "path": "notes/elgamal.hop" }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, v) =
        call(&app, "POST", "/api/fs/rename", Some(json!({ "from": "notes/elgamal.hop", "to": "proofs/elgamal.hop" })))
            .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    // The links of a PDF to formal sources stay with it.
    std::fs::write(desk.join("proofs/a.pdf"), "%PDF-").unwrap();
    std::fs::write(desk.join("proofs/a.pdf.links.json"), "{}").unwrap();
    call(&app, "POST", "/api/fs/rename", Some(json!({ "from": "proofs/a.pdf", "to": "proofs/b.pdf" }))).await;
    assert!(desk.join("proofs/b.pdf.links.json").is_file() && !desk.join("proofs/a.pdf.links.json").exists());
    let (s, v) = call(&app, "POST", "/api/fs/delete", Some(json!({ "path": "proofs" }))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(!desk.join("proofs").exists());
    assert!(std::path::Path::new(v["kept_at"].as_str().unwrap()).join("elgamal.hop").is_file());

    // An upload of bytes already present opens the existing file.
    let req = Request::post("/api/fs/upload?dir=kurt-example")
        .header("x-filename", "copy%20of%20refs.bib")
        .body(Body::from(std::fs::read(desk.join("kurt-example/refs.bib")).unwrap()))
        .unwrap();
    let (s, _, bytes) = send(&app, req).await;
    assert_eq!(s, StatusCode::OK);
    let v: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(v, json!({ "path": "kurt-example/refs.bib", "existing": true }));
}

#[tokio::test]
async fn papers_are_read_from_latex_and_from_pdf() {
    let (app, _dir) = app();
    call(&app, "POST", "/api/fs/example", Some(json!({}))).await;

    // From the sources: the false theorem is caught, the games add up.
    let (s, v) = call(&app, "POST", "/api/tex/analyze", Some(json!({ "path": "kurt-example/paper.tex" }))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["root"], "kurt-example/paper.tex");
    assert_eq!(v["analysis"]["source"], "tex");
    assert_eq!(v["analysis"]["files"][0], "kurt-example/paper.tex");
    let claims = v["analysis"]["claims"].as_array().unwrap();
    assert!(claims.iter().any(|c| c["checks"].as_array().unwrap().iter().any(|k| k["status"] == "separated")));
    let sketch = &v["analysis"]["game_sketches"][0];
    assert_eq!(sketch["check"]["claim_holds"], true);
    assert!(v["tex"]["diagnostics"].as_array().unwrap().is_empty());
    assert!(v["tex"]["labels"].as_array().unwrap().iter().any(|l| l["name"] == "thm:naor"));
    assert!(v["layout"]["nodes"].as_array().unwrap().len() >= 8);
    assert!(v["cached"].is_null());
    let (_, again) = call(&app, "POST", "/api/tex/analyze", Some(json!({ "path": "kurt-example/paper.tex" }))).await;
    assert_eq!(again["cached"], true);

    // The editor's unsaved text is what gets read.
    let broken =
        "\\documentclass{article}\\begin{document}\\begin{theorem}\\label{t} See \\ref{nowhere}.\\end{document}";
    let (s, v) =
        call(&app, "POST", "/api/tex/analyze", Some(json!({ "path": "kurt-example/paper.tex", "text": broken }))).await;
    assert_eq!(s, StatusCode::OK);
    let codes: Vec<&str> =
        v["tex"]["diagnostics"].as_array().unwrap().iter().map(|d| d["code"].as_str().unwrap()).collect();
    assert_eq!(codes, vec!["env", "ref"]);

    // From the PDF.
    let (s, v) = call(&app, "POST", "/api/pdf/analyze", Some(json!({ "path": "kurt-example/paper.pdf" }))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["analysis"]["pages"], 3);
    assert!(v["analysis"]["elements"].as_array().unwrap().iter().any(|e| e["id"] == "theorem-4.1"));

    // A selected passage.
    let (s, v) = call(
        &app,
        "POST",
        "/api/snippet",
        Some(json!({ "text": "Assuming one-way functions exist, there is a black-box construction of public-key encryption." })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["analysis"]["check"]["checks"][0]["status"], "separated");
    assert!(v["concepts"].as_array().unwrap().iter().any(|c| c["id"] == "pke"));
}

#[tokio::test]
async fn documents_compile_when_tex_is_installed() {
    if kurt_tex::engine::detect().is_empty() {
        eprintln!("no TeX engine installed; skipping");
        return;
    }
    let (app, dir) = app();
    call(&app, "POST", "/api/fs/example", Some(json!({}))).await;
    let (s, v) = call(&app, "POST", "/api/tex/compile", Some(json!({ "path": "kurt-example/paper.tex" }))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["ok"], true, "{v}");
    assert_eq!(v["log"]["errors"], 0);
    assert!(v["pdf_version"].is_string());
    // The folder holds the sources only.
    assert!(!dir.path().join("desk/kurt-example/paper.aux").exists());
    let req = Request::get("/api/tex/pdf?root=kurt-example/paper.tex").body(Body::empty()).unwrap();
    let (s, _, bytes) = send(&app, req).await;
    assert_eq!(s, StatusCode::OK);
    assert!(bytes.starts_with(b"%PDF"));

    if kurt_tex::synctex::available() {
        let (s, v) = call(
            &app,
            "POST",
            "/api/tex/forward",
            Some(json!({ "root": "kurt-example/paper.tex", "file": "kurt-example/paper.tex", "line": 100 })),
        )
        .await;
        assert_eq!(s, StatusCode::OK);
        let spot = &v["spots"][0];
        assert_eq!(spot["page"], 2, "{v}");
        let (s, v) = call(
            &app,
            "POST",
            "/api/tex/inverse",
            Some(json!({ "root": "kurt-example/paper.tex", "page": 2, "x": spot["x"], "y": spot["y"] })),
        )
        .await;
        assert_eq!(s, StatusCode::OK);
        assert_eq!(v["spot"]["file"], "kurt-example/paper.tex", "{v}");
    }

    // An error is reported in the file and at the line it occurs.
    put(
        &app,
        "/api/fs/write?path=bad/main.tex",
        "\\documentclass{article}\n\\begin{document}\n\\input{part}\n\\end{document}\n",
    )
    .await;
    put(&app, "/api/fs/write?path=bad/part.tex", "Fine.\n\nNot \\fine at all.\n").await;
    let (s, v) = call(&app, "POST", "/api/tex/compile", Some(json!({ "path": "bad/part.tex" }))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["root"], "bad/main.tex");
    let item = &v["log"]["items"][0];
    assert_eq!((item["file"].as_str(), item["line"].as_u64()), (Some("bad/part.tex"), Some(3)), "{v}");
}

/// A paper from before UTF-8 is shown as it was meant, compiled, and written
/// back as it was, byte for byte.
#[tokio::test]
async fn old_encodings_stay() {
    let (app, dir) = app();
    let file = dir.path().join("desk/old.tex");
    let old =
        b"\\documentclass{article}\n\\usepackage[latin1]{inputenc}\n\\begin{document}\nG\xF6del\n\\end{document}\n";
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, old).unwrap();
    let read = || async {
        let req = Request::get("/api/fs/read?path=old.tex&text=true").body(Body::empty()).unwrap();
        let (s, headers, bytes) = send(&app, req).await;
        assert_eq!(s, StatusCode::OK);
        let header = |name: &str| headers[name].to_str().unwrap().to_string();
        (String::from_utf8(bytes).unwrap(), header("x-kurt-encoding"), header("x-kurt-version"))
    };
    let (text, encoding, version) = read().await;
    assert!(text.contains("\nGödel\n") && encoding == "windows-1252", "{encoding}: {text}");
    if !kurt_tex::engine::detect().is_empty() {
        let (s, v) = call(&app, "POST", "/api/tex/compile", Some(json!({ "path": "old.tex" }))).await;
        assert!(s == StatusCode::OK && v["pdf_version"].is_string(), "{v}");
    }

    let uri = format!("/api/fs/write?path=old.tex&encoding={encoding}");
    let (s, v) = put(&app, &format!("{uri}&base={version}"), &text.replace("Gödel", "Gödel, Erdös")).await;
    assert_eq!((s, v["encoding"].as_str(), &v["lacked"]), (StatusCode::OK, Some("windows-1252"), &Value::Null));
    let now = std::fs::read(&file).unwrap();
    assert!(now.windows(11).any(|w| w == b"G\xF6del, Erd\xF6") && now.len() == old.len() + 7);
    assert_eq!(read().await.2, v["version"].as_str().unwrap());

    // What the old encoding lacks is not lost: the file becomes UTF-8.
    let (s, v) = put(&app, &uri, "Gödel λ\n").await;
    assert_eq!((s, v["encoding"].as_str(), v["lacked"].as_str()), (StatusCode::OK, Some("utf-8"), Some("λ")));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "Gödel λ\n");
    let (s, _) = put(&app, "/api/fs/write?path=old.tex&encoding=ebcdic", "x").await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

/// What is typed in Kurt and what another program writes both count.
#[tokio::test]
async fn two_changes_to_a_file_go_together() {
    let (app, dir) = app();
    let file = dir.path().join("desk/notes/a.tex");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let on_disk = || std::fs::read_to_string(&file).unwrap();
    let was = "One.\n\nTwo.\n\nThree.\n";
    let merge = |text: &str, clash: Option<&str>| {
        let body = json!({ "path": "notes/a.tex", "text": text, "was": was, "encoding": "utf-8", "clash": clash });
        call(&app, "POST", "/api/fs/merge", Some(body))
    };
    let (s, _) = merge(was, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    std::fs::write(&file, "Zero.\nOne.\n\nTwo.\n\nThree.\n").unwrap();
    let (s, v) = put(&app, "/api/fs/write?path=notes/a.tex&base=1-1&encoding=utf-8", "One.\n\n2.\n\nThree.\n").await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    let (s, v) = merge("One.\n\n2.\n\nThree.\n", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["edits"], json!([{ "at": 0, "length": 0, "text": "Zero.\n" }]));
    assert_eq!(on_disk(), "Zero.\nOne.\n\n2.\n\nThree.\n");
    let uri = format!("/api/fs/write?path=notes/a.tex&encoding=utf-8&base={}", v["version"].as_str().unwrap());
    let (s, _) = put(&app, &uri, "Zero.\nOne.\n\nzwei.\n\nThree.\n").await;
    assert_eq!(s, StatusCode::OK);

    // The same line changed twice: nothing happens until somebody decides.
    let mine = "One.\n\ndeux.\n\nThree.\n\nFour.\n";
    let (s, v) = merge(mine, None).await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    assert_eq!(on_disk(), "Zero.\nOne.\n\nzwei.\n\nThree.\n");
    let (s, v) = merge(mine, Some("aside")).await;
    assert_eq!((s, v["aside"].as_str()), (StatusCode::OK, Some("notes/a 2.tex")), "{v}");
    assert_eq!(std::fs::read_to_string(file.with_file_name("a 2.tex")).unwrap(), mine);
    assert_eq!(on_disk(), "Zero.\nOne.\n\nzwei.\n\nThree.\n");
    let (s, v) = merge(mine, Some("theirs")).await;
    assert_eq!((s, on_disk().as_str()), (StatusCode::OK, "Zero.\nOne.\n\nzwei.\n\nThree.\n\nFour.\n"), "{v}");
    assert_eq!(v["edits"].as_array().unwrap().len(), 2);
    let (s, _) = merge(mine, Some("mine")).await;
    assert_eq!((s, on_disk().as_str()), (StatusCode::OK, "Zero.\nOne.\n\ndeux.\n\nThree.\n\nFour.\n"));
}

#[tokio::test]
async fn the_atlas_and_the_tools() {
    let (app, _dir) = app();
    let (s, v) = call(&app, "POST", "/api/atlas", Some(json!({}))).await;
    assert_eq!(s, StatusCode::OK);
    let nodes = v["base"]["nodes"].as_array().unwrap();
    assert!(nodes.len() > 150);
    // Every concept has its place; ranked ones keep to their rows.
    let owf = nodes.iter().find(|n| n["id"] == "owf").unwrap();
    let pke = nodes.iter().find(|n| n["id"] == "pke").unwrap();
    assert!(
        owf["y"].as_f64().unwrap() > pke["y"].as_f64().unwrap(),
        "public-key encryption sits above one-way functions"
    );
    assert!(nodes.iter().all(|n| n["x"].as_f64().unwrap().is_finite() && n["r"].as_f64().unwrap() > 3.0));
    assert!(v["state"]["status"].as_object().unwrap().is_empty());
    assert_eq!(v["state"]["worlds"].as_array().unwrap().len(), 6);

    let (s, v) = call(&app, "POST", "/api/atlas/state", Some(json!({ "hypotheses": ["holds(lwe)"] }))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["status"]["pke"], "holds");
    assert_eq!(v["status"]["owf"], "holds");
    let lwe = json!({
        "atom": "holds(lwe)",
        "text": "Learning with errors is hard",
        "clause": "learning with errors is hard",
    });
    assert_eq!(v["assumed"], json!([lwe]));

    // An assumption can be added in words.
    let body = json!({ "hypotheses": ["holds(lwe)"], "assume": "P ≠ NP, LWE is hard" });
    let (s, v) = call(&app, "POST", "/api/atlas/state", Some(body)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let atoms: Vec<&str> = v["assumed"].as_array().unwrap().iter().map(|a| a["atom"].as_str().unwrap()).collect();
    assert_eq!(atoms, ["holds(lwe)", "not_subset(np, p)"]);
    let (s, v) = call(&app, "POST", "/api/atlas/state", Some(json!({ "assume": "the moon is cheese" }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");

    // What is known between two concepts comes with derivations and the
    // edges they walk along.
    let (s, v) = call(&app, "POST", "/api/atlas/relation", Some(json!({ "from": "owf", "to": "signature" }))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let known = v["known"].as_array().unwrap();
    let first = known.iter().find(|k| k["atom"].as_str().unwrap().starts_with("implies_bb(owf")).unwrap();
    assert_eq!(first["proof"]["verified"], true);
    assert!(!first["via"].as_array().unwrap().is_empty());
    let (s, v) = call(&app, "POST", "/api/atlas/relation", Some(json!({ "from": "owf", "to": "pke" }))).await;
    assert_eq!(s, StatusCode::OK);
    assert!(v["known"].as_array().unwrap().iter().any(|k| k["atom"] == "bb_separated(owf, pke)"), "{v}");

    let (s, v) = call(&app, "POST", "/api/atlas/frontier", Some(json!({ "concepts": ["owf", "owp", "pke"] }))).await;
    assert_eq!(s, StatusCode::OK);
    let open = v["open"].as_array().unwrap();
    assert!(!open.is_empty());
    for q in open.iter().take(3) {
        let (_, a) = call(&app, "POST", "/api/ask", Some(json!({ "question": q["question"] }))).await;
        let asked = format!("implies({}, {})", q["from"].as_str().unwrap(), q["to"].as_str().unwrap());
        assert_eq!(a["interpretation"]["query"], asked, "{q}");
        assert_eq!(a["response"]["decision"], "open", "{q}: {a}");
    }
    // What is known about one concept, relation by relation.
    let (s, v) = call(&app, "GET", "/api/kb/concept/kzg", None).await;
    assert_eq!(s, StatusCode::OK);
    let aspects = v["card"]["aspects"].as_array().unwrap();
    let rests = aspects.iter().find(|a| a["heading"] == "What rests on it").unwrap();
    assert_eq!(rests["items"][0]["name"], "PLONK", "{rests}");
    assert_eq!(v["card"]["traits"][0]["text"], "not post-quantum secure");

    // The same concept by its ID and as linked to; a mistyped ID is refused,
    // never taken for another.
    let uid = v["card"]["concept"]["uid"].as_str().unwrap().to_string();
    assert_eq!(v["card"]["uri"], format!("kurt://concept/{uid}"));
    let (s, w) = call(&app, "GET", &format!("/api/kb/concept/{}", uid.to_lowercase()), None).await;
    assert_eq!(s, StatusCode::OK, "{w}");
    assert_eq!(w["card"]["concept"]["id"], "kzg");
    let slip = format!("{}{}", &uid[..5], if uid.ends_with('A') { 'B' } else { 'A' });
    let (s, w) = call(&app, "GET", &format!("/api/kb/concept/{slip}"), None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{w}");
    assert!(w["error"].as_str().unwrap().contains("check character does not match"), "{w}");
    // By its entry in another system: the same concept, or the near one
    // with how it differs.
    let (s, w) = call(&app, "GET", "/api/kb/concept/Q720931", None).await;
    assert_eq!(s, StatusCode::OK, "{w}");
    assert_eq!(w["card"]["concept"]["id"], "owf");
    assert_eq!(w["card"]["elsewhere"]["same"][0]["url"], "https://math2.tamnd.com/node/RA37YDW2TY/");
    let (_, w) = call(&app, "GET", "/api/kb/concept/TAKWH3D7R6", None).await;
    assert_eq!(w["card"]["concept"]["id"], "lwe");
    assert!(w["note"].as_str().unwrap().contains("near this concept but not the same"), "{w}");
    let (s, w) = call(&app, "GET", "/api/kb/concept/zzzz", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{w}");
    assert_eq!(w["error"], "no concept `zzzz`");
    // Search puts what an ID names first, and says what is wrong with one.
    let (_, w) = call(&app, "GET", &format!("/api/search?q={uid}"), None).await;
    assert_eq!(w["concepts"][0]["id"], "kzg");
    assert_eq!(w["concepts"][0]["uid"], uid.as_str());
    let (_, w) = call(&app, "GET", &format!("/api/search?q={slip}"), None).await;
    assert!(w["note"].as_str().unwrap().contains("mistyped"), "{w}");

    // A file is checked by the tool for its extension, when installed.
    let (s, v) = call(&app, "GET", "/api/tools", None).await;
    assert_eq!(s, StatusCode::OK);
    let z3 = v.as_array().unwrap().iter().find(|t| t["tool"]["id"] == "z3").unwrap();
    if z3["status"]["available"] == true {
        put(&app, "/api/fs/write?path=square.smt2", "(declare-const x Real)\n(assert (< (* x x) 0.0))\n(check-sat)\n")
            .await;
        let (s, v) = call(&app, "POST", "/api/tools/run", Some(json!({ "path": "square.smt2" }))).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        assert_eq!(v["tool"], "z3");
        assert!(v["stdout"].as_str().unwrap().contains("unsat"), "{v}");
        // Unsaved text is checked instead of the file.
        let (_, v) = call(
            &app,
            "POST",
            "/api/tools/run",
            Some(json!({ "path": "square.smt2", "text": "(declare-const x Int)\n(assert (> x 0))\n(check-sat)\n" })),
        )
        .await;
        assert!(v["stdout"].as_str().unwrap().trim().starts_with("sat"), "{v}");
    }
    let (s, _) = call(&app, "POST", "/api/tools/run", Some(json!({ "path": "notes.txt" }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

/// The engine answers the same requests in process, from any thread.
#[test]
fn the_engine_answers_in_process() {
    let dir = tempfile::tempdir().unwrap();
    let engine = kurt_engine::Engine::open(kurt_engine::Config::new(dir.path().to_path_buf())).unwrap();
    let r = engine.request("GET", "/api/status", &[], Vec::new());
    assert_eq!(r.status, 200);
    let v: Value = serde_json::from_slice(&r.body).unwrap();
    assert_eq!(v["workspace"]["name"], "desk");

    let body = json!({ "question": "Does OWF imply PRG?" }).to_string().into_bytes();
    let r = engine.request("POST", "/api/ask", &[], body);
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));

    let r = engine.request("PUT", "/api/fs/write?path=notes.txt", &[], b"hello".to_vec());
    assert_eq!(r.status, 200);
    let r = engine.request("GET", "/api/fs/read?path=notes.txt", &[], Vec::new());
    assert_eq!(r.body, b"hello");
    assert!(r.headers.iter().any(|(k, _)| k == "x-kurt-version"));

    let engine = std::sync::Arc::new(engine);
    let threads: Vec<_> = (0..4)
        .map(|_| {
            let e = engine.clone();
            std::thread::spawn(move || e.request("GET", "/api/kb/concept/owf", &[], Vec::new()).status)
        })
        .collect();
    for t in threads {
        assert_eq!(t.join().unwrap(), 200);
    }
    assert_eq!(engine.request("GET", "/api/nothing", &[], Vec::new()).status, 404);
}
