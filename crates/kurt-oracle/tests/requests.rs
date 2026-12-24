//! What goes to the API and what comes back, against the client's own mock.

mod common;

use anthropic::ErrorType;
use anthropic::transport::mock::MockHttpClient;
use kurt_oracle::explain::{Check, Frame, Level, Paper, Phase, Place, Progress, Wish, estimate, places};
use kurt_oracle::{Oracle, OracleError};
use serde_json::{Value, json};
use tokio::sync::watch;

use common::{DRAFT, message, stream};

fn oracle(mock: &MockHttpClient) -> Oracle {
    Oracle::with_client(mock.client())
}

fn pdf() -> Paper {
    Paper::Pdf { bytes: b"%PDF-1.5 a paper".to_vec(), pages: 10 }
}

fn quiet() -> (watch::Sender<Progress>, watch::Sender<bool>, watch::Receiver<bool>) {
    let (progress, _) = watch::channel(Progress::default());
    let (stop, stopped) = watch::channel(false);
    (progress, stop, stopped)
}

/// Explains the paper to the default reader, without a limit.
async fn explained(mock: &MockHttpClient) -> Result<kurt_oracle::explain::Explanation, kurt_oracle::explain::Failure> {
    let (progress, _stop, stopped) = quiet();
    oracle(mock).explain(&pdf(), &Wish::default(), None, |_| String::new(), &progress, stopped).await
}

#[tokio::test]
async fn a_question_becomes_queries_with_the_vocabulary_at_hand() {
    let mock = MockHttpClient::new();
    let answer = json!({
        "proposals": [{ "query": "implies(owf, X)", "hypotheses": ["holds(io)"], "rationale": "what follows" }],
        "missing_concepts": ["folding"],
    });
    mock.push_json(200, message(&answer.to_string(), "end_turn", json!({ "input_tokens": 9, "output_tokens": 5 })));
    let got = oracle(&mock).propose("What follows from OWFs?", "predicates: implies/2").await.unwrap();
    assert_eq!(got.proposals[0].query, "implies(owf, X)");
    assert_eq!(got.missing_concepts, vec!["folding"]);
    let sent = mock.last_request();
    assert!(sent.header("anthropic-beta").unwrap().contains("server-side-fallback"));
    let body = sent.json();
    assert_eq!(body["model"], kurt_oracle::DEFAULT_MODEL);
    assert_eq!(body["fallbacks"], "default");
    assert_eq!(body["output_config"]["effort"], "medium");
    assert_eq!(body["output_config"]["format"]["type"], "json_schema");
    assert_eq!(body["output_config"]["format"]["schema"]["additionalProperties"], false);
    assert_eq!(body["messages"][0]["content"], "What follows from OWFs?");
    assert!(body["system"].as_str().unwrap().ends_with("predicates: implies/2"));
}

#[tokio::test]
async fn refusals_cuts_and_errors_say_what_they_are() {
    let mock = MockHttpClient::new();
    let usage = json!({ "input_tokens": 1, "output_tokens": 1 });
    let mut refused = message("", "refusal", usage.clone());
    refused["content"] = json!([]);
    refused["stop_details"] = json!({ "type": "refusal", "category": "cyber", "explanation": null });
    mock.push_json(200, refused);
    mock.push_json(200, message("{\"proposals\": [", "max_tokens", usage.clone()));
    mock.push_json(200, message("not json", "end_turn", usage));
    mock.push_api_error(401, ErrorType::Authentication, "invalid x-api-key");
    let o = oracle(&mock);
    assert!(matches!(o.propose("q", "").await, Err(OracleError::Refused(why)) if why == "cyber"));
    assert!(matches!(o.propose("q", "").await, Err(OracleError::Truncated)));
    assert!(matches!(o.propose("q", "").await, Err(OracleError::Format(_))));
    let e = o.propose("q", "").await.unwrap_err();
    assert!(matches!(&e, OracleError::Access(_)), "{e:?}");
    assert_eq!(e.to_string(), "Anthropic does not accept the key or login: invalid x-api-key");
    // Tried again twice before it counts.
    for _ in 0..3 {
        mock.push_api_error(529, ErrorType::Overloaded, "Overloaded");
    }
    assert!(matches!(o.propose("q", "").await, Err(OracleError::Busy(_))));
    assert_eq!(mock.remaining(), 0);
}

#[tokio::test]
async fn an_explanation_is_written_and_then_corrected() {
    let mock = MockHttpClient::new();
    mock.push_json(200, json!({ "input_tokens": 50_000, "context_management": null }));
    stream(&mock, DRAFT, "end_turn", [50_000, 9_000]);
    let review = r"The bound is wrong in one place.
<edit>
<find>the bound loses a
factor of two</find>
<replace>the bound loses a factor of three</replace>
</edit>
<edit><find>words that are not there</find><replace>others</replace></edit>
<reviewed/>";
    stream(&mock, review, "end_turn", [52_000, 7_000]);
    let (progress, _stop, stopped) = quiet();
    let mut seen = progress.subscribe();
    let wish = Wish { level: Level::Researcher, focus: "the  <b>reduction</b>".into(), language: "German".into() };
    let remarks = |body: &str| format!("Not in the index: {}", places(body).len());
    let done = oracle(&mock).explain(&pdf(), &wish, Some(5.0), remarks, &progress, stopped).await.unwrap();
    assert_eq!(done.title, r"Hiding from \emph{Few} Assumptions");
    assert!(done.body.starts_with(r"\section{What is proved}"));
    assert!(done.body.contains("the bound loses a factor of three, see"));
    assert_eq!((done.corrections, done.left.len(), &done.check), (1, 1, &Check::Done));
    assert_eq!((done.bill.input, done.bill.output), (102_000, 16_000));
    assert!((done.bill.dollars.unwrap() - (0.408 + 0.32)).abs() < 1e-9);
    let last = *seen.borrow_and_update();
    assert_eq!((last.phase, last.corrections, last.words), (Phase::Checking, 2, done.words));

    let sent = mock.requests();
    assert_eq!(sent.len(), 3);
    let (write, check) = (sent[1].json(), sent[2].json());
    for body in [&write, &check] {
        assert_eq!(body["model"], kurt_oracle::explain::MODEL);
        assert_eq!(body["stream"], true);
        assert_eq!(body["fallbacks"], "default");
        assert_eq!(body["output_config"]["effort"], "high");
        assert!(body.get("thinking").is_none());
        let paper = &body["messages"][0]["content"][0];
        assert_eq!(paper["type"], "document");
        assert_eq!(paper["source"]["media_type"], "application/pdf");
        assert_eq!(body["messages"].as_array().unwrap().len(), 1);
    }
    assert_eq!(write["system"], check["system"]);
    let ask = write["messages"][0]["content"][1]["text"].as_str().unwrap();
    assert!(ask.contains("The reader is a researcher in the field"));
    assert!(ask.contains("Write in German."));
    assert!(ask.contains("<focus>the b reduction /b</focus>"), "{ask}");
    let again = check["messages"][0]["content"][1]["text"].as_str().unwrap();
    assert!(again.contains("Not in the index: 3"));
    assert!(again.contains(r"\section{What is proved}"));
    assert!(!again.contains("{explanation}") && !again.contains("{remarks}"));
}

#[tokio::test]
async fn nothing_is_asked_for_that_costs_more_than_was_agreed() {
    let mock = MockHttpClient::new();
    mock.push_json(200, json!({ "input_tokens": 700_000, "context_management": null }));
    let o = oracle(&mock);
    let shown = estimate(&pdf()).unwrap().unwrap();
    assert!(shown.usual < shown.most && shown.most < 5.0, "{shown:?}");
    let (progress, _stop, stopped) = quiet();
    let failed =
        o.explain(&pdf(), &Wish::default(), Some(shown.most), |_| String::new(), &progress, stopped).await.unwrap_err();
    assert!(matches!(failed.why, OracleError::Dearer { tokens: 700_000, .. }));
    assert_eq!(failed.bill.dollars, None);
    assert_eq!(mock.requests().len(), 1);
}

#[tokio::test]
async fn what_was_paid_for_is_kept_when_the_second_reading_fails() {
    let mock = MockHttpClient::new();
    stream(&mock, DRAFT, "end_turn", [50_000, 9_000]);
    mock.push_api_error(400, ErrorType::InvalidRequest, "Your credit balance is too low");
    let done = explained(&mock).await.unwrap();
    assert!(matches!(&done.check, Check::Missing(why) if why.contains("credit balance")), "{:?}", done.check);
    assert!(done.body.contains("factor of two"));
    assert_eq!(done.bill.output, 9_000);

    // A second reading that is cut off has made its corrections until then.
    stream(&mock, DRAFT, "end_turn", [50_000, 9_000]);
    let half = "<edit><find>a factor of two</find><replace>nothing</replace></edit>\n<edit><find>The disting";
    stream(&mock, half, "max_tokens", [50_000, 80_000]);
    let done = explained(&mock).await.unwrap();
    assert!(matches!(done.check, Check::Broken(_)));
    assert!(done.body.contains("the bound loses nothing"));
}

#[tokio::test]
async fn an_explanation_that_breaks_off_ends_with_a_whole_paragraph() {
    let mock = MockHttpClient::new();
    let cut = DRAFT.split("\\section{Notes").next().unwrap();
    let cut = format!("{cut}\\begin{{enumerate}}\n\\item One.\n\n\\item Two, where \\[ x = ");
    stream(&mock, &cut, "max_tokens", [50_000, 80_000]);
    stream(&mock, "<reviewed/>", "end_turn", [50_000, 1_000]);
    let done = explained(&mock).await.unwrap();
    assert!(done.cut.is_some());
    assert!(done.body.ends_with("enough to read."), "{}", done.body);
    let frame = Frame { file: "p.pdf", level: Level::Graduate, date: "1 May 2026", find: &|_| Place::Unknown };
    assert!(done.document(&frame).contains("The end of the explanation is missing."));
}

#[tokio::test]
async fn a_person_can_stop_it() {
    let mock = MockHttpClient::new();
    mock.push_stall();
    let (progress, stop, stopped) = quiet();
    // With real time, or the request would end at once.
    let client = anthropic::Client::builder().api_key("test-key").http_client(mock.clone()).build().unwrap();
    let (o, paper, wish) = (Oracle::with_client(client), pdf(), Wish::default());
    let work = o.explain(&paper, &wish, None, |_| String::new(), &progress, stopped);
    stop.send_replace(true);
    assert!(matches!(work.await.unwrap_err().why, OracleError::Stopped));
}

#[tokio::test]
async fn a_text_without_a_proof_is_no_explanation() {
    let mock = MockHttpClient::new();
    stream(&mock, "<unsuitable>It is a list of open problems.</unsuitable>", "end_turn", [5_000, 40]);
    let failed = explained(&mock).await.unwrap_err();
    assert_eq!(failed.to_string(), "Claude found no proof to explain: It is a list of open problems.");
    assert_eq!(failed.bill.input, 5_000);
    let long = Paper::Pdf { bytes: Vec::new(), pages: 900 };
    assert!(estimate(&long).unwrap_err().contains("900 pages"));
}

/// When a safeguard declines a request on its way, another model goes on:
/// both have worked, and what the first one wrote stays.
#[tokio::test]
async fn every_model_that_worked_is_paid_for() {
    let mock = MockHttpClient::new();
    let (first, second) = DRAFT.split_at(DRAFT.find("\\section{The proof}").unwrap());
    let mut whole = message(
        first,
        "end_turn",
        json!({
            "input_tokens": 50_000, "output_tokens": 6_000, "iterations": [
                { "type": "message", "model": "claude-opus-5-6", "input_tokens": 50_000, "output_tokens": 3_000,
                  "cache_read_input_tokens": 0, "cache_creation_input_tokens": 0, "cache_creation": null },
                { "type": "fallback_message", "model": "claude-opus-4-8", "input_tokens": 50_000, "output_tokens": 6_000,
                  "cache_read_input_tokens": 0, "cache_creation_input_tokens": 0, "cache_creation": null },
            ],
        }),
    );
    whole["model"] = json!("claude-opus-4-8");
    whole["content"].as_array_mut().unwrap().extend([
        json!({ "type": "fallback", "from": { "model": "claude-opus-5-6" }, "to": { "model": "claude-opus-4-8" },
            "trigger": { "type": "refusal", "category": "cyber" } }),
        json!({ "type": "text", "text": second }),
    ]);
    let blocks = whole["content"].as_array().unwrap().clone();
    let mut start = whole.clone();
    start["content"] = json!([]);
    start["stop_reason"] = Value::Null;
    let mut events = vec![json!({ "type": "message_start", "message": start })];
    for (i, block) in blocks.iter().enumerate() {
        events.push(json!({ "type": "content_block_start", "index": i, "content_block": block }));
        events.push(json!({ "type": "content_block_stop", "index": i }));
    }
    events.push(json!({ "type": "message_delta", "delta": { "stop_reason": "end_turn", "stop_sequence": null },
        "usage": whole["usage"] }));
    events.push(json!({ "type": "message_stop" }));
    mock.push_events(events.iter().map(|e| (e["type"].as_str().unwrap_or_default().to_string(), e.clone())));
    stream(&mock, "<reviewed/>", "end_turn", [50_000, 1_000]);
    let done = explained(&mock).await.unwrap();
    assert!(done.body.contains("What is proved") && done.body.contains("Notes for careful readers"));
    assert_eq!(done.model, "claude-opus-4-8");
    assert_eq!(done.bill.models, vec!["claude-opus-5-6", "claude-opus-4-8"]);
    assert_eq!((done.bill.input, done.bill.output), (150_000, 10_000));
    let dollars = 0.2 + 0.06 + 0.25 + 0.15 + 0.2 + 0.02;
    assert!((done.bill.dollars.unwrap() - dollars).abs() < 1e-9, "{:?}", done.bill);
}
