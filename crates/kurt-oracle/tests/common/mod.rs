//! The client's own mock, with the answers of the API.

pub mod answers;

use anthropic::transport::mock::MockHttpClient;

pub use answers::{DRAFT, events, message};

/// Has the mock answer with a stream.
pub fn stream(mock: &MockHttpClient, text: &str, stop: &str, tokens: [i64; 2]) {
    let events = events(text, stop, tokens);
    mock.push_events(events.iter().map(|e| (e["type"].as_str().unwrap_or_default().to_string(), e.clone())));
}
