//! `kurt explain` from end to end, with a small server in the place of the
//! API.

#![allow(clippy::unwrap_used)]

#[path = "../../kurt-oracle/tests/common/answers.rs"]
mod answers;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex};

use answers::{DRAFT, events, message};
use serde_json::{Value, json};

/// What a request gets.
#[derive(Clone)]
enum Answer {
    Json(Value),
    Stream(Vec<Value>),
    /// None, and no end either.
    Silence,
}

/// What came with a request: its head in small letters, and its body.
type Heard = Arc<Mutex<Vec<(String, Value)>>>;

/// Answers one request after the other.
fn server(answers: Vec<Answer>) -> (String, Heard) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let heard = Heard::default();
    let log = heard.clone();
    std::thread::spawn(move || {
        let mut open: Vec<TcpStream> = Vec::new();
        for answer in answers {
            let (mut stream, _) = listener.accept().unwrap();
            log.lock().unwrap().push(request(&stream));
            let (kind, body) = match answer {
                Answer::Json(v) => ("application/json", v.to_string()),
                Answer::Stream(events) => {
                    let one = |e: &Value| format!("event: {}\ndata: {e}\n\n", e["type"].as_str().unwrap());
                    ("text/event-stream", events.iter().map(one).collect())
                }
                Answer::Silence => {
                    open.push(stream);
                    continue;
                }
            };
            let head = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                body.len()
            );
            stream.write_all(format!("{head}{body}").as_bytes()).unwrap();
        }
        // Until the test ends.
        std::thread::park();
        drop(open);
    });
    (url, heard)
}

fn request(stream: &TcpStream) -> (String, Value) {
    let mut reader = BufReader::new(stream);
    let mut head = String::new();
    while !head.ends_with("\r\n\r\n") {
        reader.read_line(&mut head).unwrap();
    }
    let head = head.to_lowercase();
    let length = head.split("content-length: ").nth(1).and_then(|s| s.split("\r\n").next()).unwrap();
    let mut body = vec![0; length.parse().unwrap()];
    reader.read_exact(&mut body).unwrap();
    (head, serde_json::from_slice(&body).unwrap())
}

/// The program as in a home of its own, with a paper there.
fn kurt(home: &Path, url: Option<&str>, args: &[&str]) -> Command {
    let paper = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/desk/paper.pdf");
    std::fs::copy(paper, home.join("paper.pdf")).unwrap();
    let mut c = Command::new(env!("CARGO_BIN_EXE_kurt"));
    c.env_clear().env("HOME", home).env("XDG_DATA_HOME", home.join("data"));
    if let Some(url) = url {
        c.env("ANTHROPIC_API_KEY", "sk-ant-test").env("ANTHROPIC_BASE_URL", url);
    }
    c.arg("explain").arg(home.join("paper.pdf")).args(args).stdin(Stdio::null());
    c.stdout(Stdio::piped()).stderr(Stdio::piped());
    c
}

fn told(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn count(tokens: i64) -> Answer {
    Answer::Json(json!({ "input_tokens": tokens, "context_management": null }))
}

#[test]
fn nothing_is_sent_without_access_or_without_a_yes() {
    let home = tempfile::tempdir().unwrap();
    let o = kurt(home.path(), None, &["--yes"]).output().unwrap();
    assert!(!o.status.success() && told(&o).contains("Sign in with `ant auth login`"), "{}", told(&o));

    let (url, heard) = server(vec![]);
    let o = kurt(home.path(), Some(&url), &[]).output().unwrap();
    let said = told(&o);
    assert!(!o.status.success() && said.contains("nobody is here to agree to that"), "{said}");
    assert!(said.contains("paper.pdf (3 pages) goes to Anthropic twice"), "{said}");
    assert!(said.contains("Claude (claude-opus-5-6) works on the account of ANTHROPIC_API_KEY; that usually costs"));
    // It costs more than it looked like, and nobody is there to agree.
    let (dear, asked) = server(vec![count(900_000)]);
    let o = kurt(home.path(), Some(&dear), &["--yes"]).output().unwrap();
    assert!(!o.status.success() && told(&o).contains("more than Kurt had estimated"), "{}", told(&o));
    assert_eq!((heard.lock().unwrap().len(), asked.lock().unwrap().len()), (0, 1));
    assert!(!home.path().join("paper-explained.tex").exists());
}

#[test]
fn the_explanation_is_written_beside_the_paper() {
    let home = tempfile::tempdir().unwrap();
    let edit = "<edit><find>loses a factor of two</find><replace>loses nothing</replace></edit><reviewed/>";
    let all = || {
        vec![
            count(20_000),
            Answer::Stream(events(DRAFT, "end_turn", [20_000, 9_000])),
            Answer::Stream(events(edit, "end_turn", [22_000, 3_000])),
        ]
    };
    let (url, heard) = server(all());
    let o = kurt(home.path(), Some(&url), &["--yes", "--level", "researcher"]).output().unwrap();
    let said = told(&o);
    assert!(o.status.success(), "{said}");
    let file = PathBuf::from(String::from_utf8(o.stdout.clone()).unwrap().trim());
    assert_eq!(file, home.path().join("paper-explained.tex"));
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("loses nothing") && text.contains(r"\href[page=#1]{paper.pdf}{#2}"), "{text}");
    assert!(said.contains("1 correction by the second reading, $0.41"), "{said}");
    assert!(said.contains("did not find in the paper: page 4, Lemma 9."), "{said}");
    let heard = heard.lock().unwrap();
    assert_eq!(heard.len(), 3);
    assert!(heard.iter().all(|(head, _)| head.contains("authorization: bearer sk-ant-test")), "{}", heard[0].0);
    assert!(heard[1].1["messages"][0]["content"][1]["text"].as_str().unwrap().contains("a researcher in the field"));

    // Another folder has another way to the paper; and nothing is written
    // over, which shows before anything is sent.
    std::fs::create_dir(home.path().join("notes")).unwrap();
    let out = home.path().join("notes/x.tex");
    let args = ["--yes", "--out", out.to_str().unwrap()];
    let (url, _) = server(all());
    let o = kurt(home.path(), Some(&url), &args).output().unwrap();
    assert!(o.status.success(), "{}", told(&o));
    assert!(std::fs::read_to_string(&out).unwrap().contains(r"\href[page=#1]{../paper.pdf}{#2}"));
    let (url, heard) = server(vec![]);
    let o = kurt(home.path(), Some(&url), &args).output().unwrap();
    assert!(!o.status.success() && told(&o).contains("exists already"), "{}", told(&o));
    assert!(heard.lock().unwrap().is_empty());
}

/// What was paid for is not lost when the second reading fails.
#[test]
fn a_reading_that_fails_leaves_the_first_text() {
    let home = tempfile::tempdir().unwrap();
    let (url, _) = server(vec![
        count(20_000),
        Answer::Stream(events(DRAFT, "end_turn", [20_000, 9_000])),
        Answer::Json(message("not a stream", "end_turn", json!({ "input_tokens": 1, "output_tokens": 1 }))),
    ]);
    let o = kurt(home.path(), Some(&url), &["--yes"]).output().unwrap();
    assert!(o.status.success() && told(&o).contains("It was not checked to the end"), "{}", told(&o));
    assert!(home.path().join("paper-explained.tex").exists());
}

#[cfg(unix)]
#[test]
fn an_interrupt_ends_it() {
    let home = tempfile::tempdir().unwrap();
    let (url, heard) = server(vec![count(20_000), Answer::Silence]);
    let mut child = kurt(home.path(), Some(&url), &["--yes"]).spawn().unwrap();
    while heard.lock().unwrap().len() < 2 {
        assert!(child.try_wait().unwrap().is_none(), "it ended before it asked");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    Command::new("kill").args(["-INT", &child.id().to_string()]).status().unwrap();
    let o = child.wait_with_output().unwrap();
    assert!(!o.status.success() && told(&o).trim_end().ends_with("stopped"), "{}", told(&o));
    assert!(!home.path().join("paper-explained.tex").exists());
}
