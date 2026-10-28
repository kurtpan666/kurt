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
    let state = kurt_server::load_state(kurt_server::Config::new(dir.path().to_path_buf())).unwrap();
    (kurt_server::router(Arc::new(state)), dir)
}

async fn call(app: &axum::Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri).header("host", "127.0.0.1:7878");
    if method != "GET" {
        req = req.header("x-kurt", "test").header("content-type", "application/json");
    }
    let req = req.body(body.map(|b| Body::from(b.to_string())).unwrap_or_else(Body::empty)).unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

#[tokio::test]
async fn answers_are_checked_and_requests_are_guarded() {
    let (app, _dir) = app();
    let (s, v) = call(&app, "GET", "/api/status", None).await;
    assert_eq!(s, StatusCode::OK);
    assert!(v["kb"]["concepts"].as_u64().unwrap() > 200);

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

    // The certificate exports and re-checks.
    let cert = proof["certificate"].clone();
    let (s, v) = call(&app, "POST", "/api/proof/check", Some(json!({ "certificate": cert }))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["verified"], true);
    let (s, v) = call(&app, "POST", "/api/proof/export", Some(json!({ "certificate": cert, "target": "lean" }))).await;
    assert_eq!(s, StatusCode::OK);
    assert!(v["text"].as_str().unwrap().contains("theorem"));

    // Maps come laid out.
    let (s, v) = call(&app, "POST", "/api/map/complexity", Some(json!({ "hypotheses": ["subset(np, p)"] }))).await;
    assert_eq!(s, StatusCode::OK);
    assert!(!v["map"]["collapses"].as_array().unwrap().is_empty());
    assert!(v["layout"]["width"].as_f64().unwrap() > 0.0);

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

    // The corpus is seeded from the bibliography.
    let (s, v) = call(&app, "GET", "/api/corpus/search?q=IOP&limit=5", None).await;
    assert_eq!(s, StatusCode::OK);
    assert!(v["total"].as_u64().unwrap() > 0);

    // The example paper is analysed and its false theorem is caught.
    let (s, v) = call(&app, "POST", "/api/papers/example", Some(json!({}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let claims = v["analysis"]["claims"].as_array().unwrap();
    assert!(claims.iter().any(|c| c["checks"].as_array().unwrap().iter().any(|k| k["status"] == "separated")));

    // Guard: no X-Kurt header, foreign Host, foreign Origin.
    let req = Request::post("/api/ask")
        .header("host", "127.0.0.1:7878")
        .header("content-type", "application/json")
        .body(Body::from("{}"))
        .unwrap();
    assert_eq!(app.clone().oneshot(req).await.unwrap().status(), StatusCode::FORBIDDEN);
    let req = Request::get("/api/status").header("host", "evil.example").body(Body::empty()).unwrap();
    assert_eq!(app.clone().oneshot(req).await.unwrap().status(), StatusCode::FORBIDDEN);
    let req = Request::post("/api/ask")
        .header("host", "127.0.0.1:7878")
        .header("x-kurt", "1")
        .header("origin", "http://evil.example")
        .header("content-type", "application/json")
        .body(Body::from("{\"question\":\"x\"}"))
        .unwrap();
    assert_eq!(app.clone().oneshot(req).await.unwrap().status(), StatusCode::FORBIDDEN);

    // The interface is served, with the SPA fallback.
    let req = Request::get("/concepts").header("host", "localhost:7878").body(Body::empty()).unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
}
