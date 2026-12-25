//! Explanations end to end, with the client's own mock in the place of the
//! API.

#![allow(clippy::unwrap_used)]

#[path = "../../kurt-oracle/tests/common/mod.rs"]
mod common;

use std::sync::Arc;
use std::time::Duration;

use anthropic::transport::mock::MockHttpClient;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::{DRAFT, message, stream};
use http_body_util::BodyExt;
use kurt_oracle::Oracle;
use serde_json::{Value, json};
use tower::ServiceExt;

struct App {
    router: axum::Router,
    state: kurt_engine::Shared,
    dir: tempfile::TempDir,
    mock: MockHttpClient,
}

impl App {
    fn new() -> App {
        let dir = tempfile::tempdir().unwrap();
        let state = Arc::new(kurt_engine::load_state(kurt_engine::Config::new(dir.path().to_path_buf())).unwrap());
        let mock = MockHttpClient::new();
        state.reach_claude_with(Oracle::with_client(mock.client()));
        let desk = dir.path().join("desk");
        std::fs::create_dir_all(&desk).unwrap();
        for name in ["paper.pdf", "paper.tex", "refs.bib"] {
            let example = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/desk/");
            std::fs::copy(format!("{example}{name}"), desk.join(name)).unwrap();
        }
        App { router: kurt_engine::router(state.clone()), state, dir, mock }
    }

    async fn call(&self, method: &str, uri: &str, body: Value) -> (StatusCode, Value) {
        let req = Request::builder().method(method).uri(uri).header("content-type", "application/json");
        let body = if body.is_null() { Body::empty() } else { Body::from(body.to_string()) };
        let res = self.router.clone().oneshot(req.body(body).unwrap()).await.unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    /// Waits for what comes of the explanation.
    async fn end(&self) -> Value {
        for _ in 0..600 {
            let (_, v) = self.call("GET", "/api/explain/state", Value::Null).await;
            if v["running"] == false {
                return v;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("it does not come to an end");
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.dir.path().join("desk").join(name)).unwrap()
    }

    /// What the program sent the `n`th time.
    fn sent(&self, n: usize) -> Value {
        self.mock.requests()[n].json()
    }
}

#[tokio::test]
async fn a_plan_says_what_is_sent_and_what_it_costs() {
    let app = App::new();
    let (s, v) = app.call("POST", "/api/explain/plan", json!({ "path": "paper.pdf" })).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!((v["sent"]["kind"].as_str(), v["sent"]["pages"].as_u64()), (Some("pdf"), Some(3)));
    assert!(v["estimate"]["usual"].as_f64().unwrap() < v["estimate"]["most"].as_f64().unwrap());
    assert_eq!(v["claude"]["explains"], "claude-opus-5-6");
    assert!(v["problem"].is_null());
    let (_, v) = app.call("POST", "/api/explain/plan", json!({ "path": "paper.tex" })).await;
    assert_eq!((v["sent"]["kind"].as_str(), v["sent"]["files"].as_u64()), (Some("latex"), Some(1)), "{v}");
    let (s, _) = app.call("POST", "/api/explain/plan", json!({ "path": "nothing.pdf" })).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    // Nothing was sent for that.
    assert!(app.mock.requests().is_empty());
    let (_, v) = app.call("GET", "/api/explain/state", Value::Null).await;
    assert!(v.is_null());
}

#[tokio::test]
async fn an_explanation_is_put_beside_its_paper() {
    let app = App::new();
    app.mock.push_json(200, json!({ "input_tokens": 20_000, "context_management": null }));
    stream(&app.mock, DRAFT, "end_turn", [20_000, 9_000]);
    let edit = "<edit><find>loses a factor of two</find><replace>loses nothing</replace></edit><reviewed/>";
    stream(&app.mock, edit, "end_turn", [22_000, 3_000]);
    let order = json!({ "path": "paper.pdf", "level": "researcher", "focus": "", "language": "English", "most": 4.0 });
    let (s, v) = app.call("POST", "/api/explain/start", order).await;
    assert_eq!((s, v["running"].as_bool()), (StatusCode::OK, Some(true)), "{v}");
    let v = app.end().await;
    assert_eq!(v["error"], Value::Null, "{v}");
    assert_eq!(v["result"]["path"], "paper-explained.tex");
    assert_eq!((v["corrections"].as_u64(), v["result"]["check"]["kind"].as_str()), (Some(1), Some("done")));
    assert_eq!(v["result"]["missing"], json!(["page 4", "Lemma 9"]));
    assert!((v["bill"]["dollars"].as_f64().unwrap() - 0.408).abs() < 1e-9, "{v}");
    // The places have the pages that Kurt found, and it says which it missed.
    let text = app.read("paper-explained.tex");
    assert!(text.contains(r"\paper[2]{Theorem 3.2}") && text.contains("loses nothing"), "{text}");
    assert!(text.contains("Of the 3 places in the paper that it names, Kurt did not find page 4 and Lemma 9."));
    assert!(text.contains(r"\href[page=#1]{paper.pdf}{#2}") && text.contains("for a researcher in the field"));
    // The paper goes as it is, and the second reader learns what Kurt saw.
    let sent = app.sent(1);
    assert_eq!(sent["messages"][0]["content"][0]["source"]["media_type"], "application/pdf");
    let review = app.sent(2)["messages"][0]["content"][1]["text"].as_str().unwrap().to_string();
    assert!(review.contains("- The explanation names Lemma 9, which the program did not find in the paper."));
    assert!(review.contains("On Theorem 4.1") && review.contains("there is none"), "{review}");
}

#[tokio::test]
async fn a_source_is_explained_in_a_file_that_was_not_there() {
    let app = App::new();
    std::fs::write(app.dir.path().join("desk/paper-explained.tex"), "mine").unwrap();
    stream(&app.mock, DRAFT, "end_turn", [20_000, 9_000]);
    stream(&app.mock, "<reviewed/>", "end_turn", [22_000, 3_000]);
    let (s, v) = app.call("POST", "/api/explain/start", json!({ "path": "paper.tex" })).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let v = app.end().await;
    let name = v["result"]["path"].as_str().unwrap_or_else(|| panic!("{v}")).to_string();
    assert_eq!(name, "paper-explained 2.tex");
    assert_eq!(app.read("paper-explained.tex"), "mine");
    let sent = app.sent(0)["messages"][0]["content"][0]["source"]["data"].as_str().unwrap().to_string();
    assert!(sent.contains("Theorem 3.2 (\\label{"), "{}", &sent[sent.len() - 1500..]);
    assert!(sent.contains("[HILL99] "));
    if kurt_tex::engine::detect().is_empty() {
        return;
    }
    let (s, v) = app.call("POST", "/api/tex/compile", json!({ "path": name })).await;
    assert_eq!((s, v["ok"].as_bool(), v["log"]["errors"].as_u64()), (StatusCode::OK, Some(true), Some(0)), "{v}");
}

#[tokio::test]
async fn one_at_a_time_and_a_person_can_stop_it() {
    let app = App::new();
    app.mock.push_stall();
    // With real time, or the request would end at once.
    let client = anthropic::Client::builder().api_key("test-key").http_client(app.mock.clone()).build().unwrap();
    app.state.reach_claude_with(Oracle::with_client(client));
    let (s, _) = app.call("POST", "/api/explain/start", json!({ "path": "paper.pdf" })).await;
    assert_eq!(s, StatusCode::OK);
    let (s, v) = app.call("POST", "/api/explain/start", json!({ "path": "paper.tex" })).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    let (_, v) = app.call("POST", "/api/explain/stop", Value::Null).await;
    assert_eq!((v["running"].as_bool(), v["stopping"].as_bool()), (Some(true), Some(true)));
    let v = app.end().await;
    assert_eq!((v["stopped"].as_bool(), v["error"].as_str()), (Some(true), Some("stopped")), "{v}");
    assert!(!app.dir.path().join("desk/paper-explained.tex").exists());

    // The bound that was agreed holds, and the answer says what it would be.
    let app = App::new();
    app.mock.push_json(200, json!({ "input_tokens": 900_000, "context_management": null }));
    let (s, _) = app.call("POST", "/api/explain/start", json!({ "path": "paper.pdf", "most": 4.0 })).await;
    assert_eq!(s, StatusCode::OK);
    let v = app.end().await;
    assert_eq!(v["dearer"]["tokens"], 900_000, "{v}");
    assert!(v["dearer"]["most"].as_f64().unwrap() > 7.0 && v["error"].as_str().unwrap().contains("more than Kurt"));
    // A paper that is gone comes to an end as well.
    let (s, _) = app.call("POST", "/api/explain/start", json!({ "path": "gone.pdf" })).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(app.end().await["error"], "no file `gone.pdf`");
}

#[tokio::test]
async fn claude_reads_questions_only_if_the_person_allows_it() {
    let app = App::new();
    let (_, v) = app.call("GET", "/api/claude", Value::Null).await;
    assert_eq!((&v["access"]["kind"], &v["questions"]), (&json!("key"), &json!(false)), "{v}");
    let (_, v) = app.call("GET", "/api/status", Value::Null).await;
    assert!(v["oracle"].is_null());
    let (s, _) = app.call("POST", "/api/oracle", json!({ "question": "What of it?" })).await;
    assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE);

    let (_, v) = app.call("PUT", "/api/claude", json!({ "questions": true })).await;
    assert_eq!((&v["access"]["kind"], &v["questions"]), (&json!("key"), &json!(true)), "{v}");
    let answer = json!({
        "proposals": [
            { "query": "implies(owf, prg)", "hypotheses": [], "rationale": "generators" },
            { "query": "implies(owf, ", "hypotheses": [], "rationale": "not a query" },
        ],
        "missing_concepts": [],
    });
    app.mock.push_json(200, message(&answer.to_string(), "end_turn", json!({ "input_tokens": 9, "output_tokens": 5 })));
    let (s, v) = app.call("POST", "/api/oracle", json!({ "question": "What of it?" })).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!((&v["results"][0]["status"], &v["results"][1]["status"]), (&json!("verified"), &json!("invalid")));

    // A key is taken as it is, and never shown again.
    let (s, v) = app.call("PUT", "/api/claude", json!({ "key": " sk-ant-test " })).await;
    assert_eq!((s, &v["access"]["kind"]), (StatusCode::OK, &json!("key")));
    assert!(!v.to_string().contains("sk-ant") && !format!("{:?}", app.state).contains("sk-ant"));
    let (s, _) = app.call("PUT", "/api/claude", json!({ "key": "two\nlines" })).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}
