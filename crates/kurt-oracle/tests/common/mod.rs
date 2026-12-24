//! Answers of the API, for tests here and in the engine.

use anthropic::transport::mock::MockHttpClient;
use serde_json::{Value, json};

/// A message as the API sends it.
pub fn message(text: &str, stop: &str, usage: Value) -> Value {
    json!({
        "id": "msg_1", "type": "message", "role": "assistant", "model": "claude-opus-5-6",
        "content": [{ "type": "text", "text": text }],
        "stop_reason": stop, "stop_sequence": null, "stop_details": null, "usage": usage,
    })
}

/// The same as a stream: `tokens` are those read and those written.
pub fn stream(mock: &MockHttpClient, text: &str, stop: &str, tokens: [i64; 2]) {
    let mut start = message("", "", json!({ "input_tokens": tokens[0], "output_tokens": 1 }));
    start["content"] = json!([]);
    start["stop_reason"] = Value::Null;
    let mut events = vec![
        json!({ "type": "message_start", "message": start }),
        json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "text", "text": "" } }),
    ];
    let chars: Vec<char> = text.chars().collect();
    for part in chars.chunks(17) {
        let part: String = part.iter().collect();
        events.push(
            json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": part } }),
        );
    }
    events.push(json!({ "type": "content_block_stop", "index": 0 }));
    events.push(json!({ "type": "message_delta", "delta": { "stop_reason": stop, "stop_sequence": null },
        "usage": { "output_tokens": tokens[1] } }));
    events.push(json!({ "type": "message_stop" }));
    mock.push_events(events.iter().map(|e| (e["type"].as_str().unwrap_or_default().to_string(), e.clone())));
}

pub const DRAFT: &str = r"<title>Hiding from \emph{Few} Assumptions</title>
<authors>A. Author, B. Writer</authors>
<summary>Commitments follow from one-way functions, because a generator stretches.</summary>
<explanation>
\section{What is proved}
Every one-way function gives a commitment scheme that is hiding, as \paper{Theorem 3.2} says; the bound loses a factor of two, see \paper{page 4}.
A generator stretches its seed, by \paper{Lemma 9}, and the receiver sends the first message.

\section{The proof}
The distinguisher runs the adversary on a string that is random, and wins with half its advantage. Here is one more sentence so that there is enough to read.

\section{Notes for careful readers}
Nothing to list. This is no verification of the proof.
</explanation>";
