//! # kurt-oracle
//!
//! An optional oracle backed by Claude. Given a research question and the
//! vocabulary of the knowledge base, it proposes Kurt Logic queries and
//! hypotheses. Kurt never trusts a proposal: each one is parsed, run by the
//! engine and its answers checked by the kernel; a proposal that does not
//! parse or yields nothing is shown as an unverified suggestion.
//!
//! Enabled when `ANTHROPIC_API_KEY` (or `ANTHROPIC_AUTH_TOKEN`) is set.
//! Rust has no official Anthropic SDK, so this calls the Messages API over
//! HTTP.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const API_URL: &str = "https://api.anthropic.com/v1/messages";
pub const API_VERSION: &str = "2026-10-21";
pub const DEFAULT_MODEL: &str = "claude-opus-5-5";
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";

#[derive(Clone, Debug)]
enum Credential {
    ApiKey(String),
    Bearer(String),
}

#[derive(Clone, Debug)]
pub struct Oracle {
    credential: Credential,
    pub model: String,
    pub url: String,
    agent: ureq::Agent,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Proposal {
    /// A Kurt Logic query, e.g. `implies(owf, X)`.
    pub query: String,
    /// Ground atoms to assume, e.g. `holds(io)`.
    pub hypotheses: Vec<String>,
    pub rationale: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Proposals {
    pub proposals: Vec<Proposal>,
    /// Concepts the question needs that the vocabulary lacks.
    pub missing_concepts: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum OracleError {
    #[error("the oracle is not configured (set ANTHROPIC_API_KEY)")]
    NotConfigured,
    #[error("request failed: {0}")]
    Http(String),
    #[error("API error {status}: {message}")]
    Api { status: u16, message: String },
    #[error("the model declined the request ({0})")]
    Refused(String),
    #[error("the response was cut off")]
    Truncated,
    #[error("unexpected response: {0}")]
    Format(String),
}

const SYSTEM: &str = "You help Kurt, a cryptographic research assistant whose answers are derivations checked by a proof kernel. \
Translate the user's research question into queries in Kurt Logic, a Horn-clause language. \
Atoms look like predicate(arg, ...); variables start with an uppercase letter; constants are the concept ids listed below. \
Use only the listed predicates and concept ids. Hypotheses must be ground atoms. \
Prefer several small queries over one large one. Your output is a proposal: Kurt will run each query and only report what its kernel verifies, \
so do not state results yourself; explain in the rationale what each query would establish.";

fn schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["proposals", "missing_concepts"],
        "properties": {
            "proposals": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["query", "hypotheses", "rationale"],
                    "properties": {
                        "query": { "type": "string" },
                        "hypotheses": { "type": "array", "items": { "type": "string" } },
                        "rationale": { "type": "string" }
                    }
                }
            },
            "missing_concepts": { "type": "array", "items": { "type": "string" } }
        }
    })
}

impl Oracle {
    /// From the environment: `ANTHROPIC_API_KEY` or `ANTHROPIC_AUTH_TOKEN`,
    /// and optionally `KURT_ORACLE_MODEL` and `ANTHROPIC_BASE_URL`.
    pub fn from_env() -> Option<Oracle> {
        let credential = match (std::env::var("ANTHROPIC_API_KEY"), std::env::var("ANTHROPIC_AUTH_TOKEN")) {
            (Ok(k), _) if !k.is_empty() => Credential::ApiKey(k),
            (_, Ok(t)) if !t.is_empty() => Credential::Bearer(t),
            _ => return None,
        };
        let url = std::env::var("ANTHROPIC_BASE_URL")
            .map(|b| format!("{}/v1/messages", b.trim_end_matches('/')))
            .unwrap_or_else(|_| API_URL.to_string());
        let model = std::env::var("KURT_ORACLE_MODEL").unwrap_or_else(|_| DEFAULT_MODEL.to_string());
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(600)))
            .http_status_as_error(false)
            .build()
            .into();
        Some(Oracle { credential, model, url, agent })
    }

    pub fn describe(&self) -> Value {
        json!({ "model": self.model, "trusted": false })
    }

    /// The request body (public for tests).
    pub fn request_body(&self, question: &str, vocabulary: &str) -> Value {
        json!({
            "model": self.model,
            "max_tokens": 16000,
            "system": format!("{SYSTEM}\n\n{vocabulary}"),
            "output_config": {
                "effort": "medium",
                "format": { "type": "json_schema", "schema": schema() }
            },
            "fallbacks": "default",
            "messages": [{ "role": "user", "content": question }]
        })
    }

    /// Asks for proposals. `vocabulary` lists predicates and concept ids.
    pub fn propose(&self, question: &str, vocabulary: &str) -> Result<Proposals, OracleError> {
        let body = self.request_body(question, vocabulary);
        let mut req = self
            .agent
            .post(&self.url)
            .header("content-type", "application/json")
            .header("anthropic-version", API_VERSION);
        req = match &self.credential {
            Credential::ApiKey(k) => req.header("x-api-key", k).header("anthropic-beta", FALLBACK_BETA),
            Credential::Bearer(t) => req
                .header("authorization", &format!("Bearer {t}"))
                .header("anthropic-beta", &format!("oauth-2025-04-20,{FALLBACK_BETA}")),
        };
        let mut res = req.send(body.to_string()).map_err(|e| OracleError::Http(e.to_string()))?;
        let status = res.status().as_u16();
        let text = res.body_mut().read_to_string().map_err(|e| OracleError::Http(e.to_string()))?;
        let v: Value = serde_json::from_str(&text).map_err(|e| OracleError::Format(e.to_string()))?;
        if status >= 400 {
            let message = v["error"]["message"].as_str().unwrap_or(&text).to_string();
            return Err(OracleError::Api { status, message });
        }
        parse_response(&v)
    }
}

/// Reads a Messages API response: checks the stop reason, then parses the
/// JSON text block.
pub fn parse_response(v: &Value) -> Result<Proposals, OracleError> {
    match v["stop_reason"].as_str() {
        Some("refusal") => {
            let cat = v["stop_details"]["category"].as_str().unwrap_or("unspecified");
            return Err(OracleError::Refused(cat.to_string()));
        }
        Some("max_tokens") => return Err(OracleError::Truncated),
        _ => {}
    }
    let text: String = v["content"]
        .as_array()
        .ok_or_else(|| OracleError::Format("no content".into()))?
        .iter()
        .filter(|b| b["type"] == "text")
        .filter_map(|b| b["text"].as_str())
        .collect();
    serde_json::from_str(&text).map_err(|e| OracleError::Format(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_responses() {
        let ok = json!({
            "stop_reason": "end_turn",
            "content": [{ "type": "thinking", "thinking": "" }, { "type": "text", "text": "{\"proposals\":[{\"query\":\"implies(owf, X)\",\"hypotheses\":[],\"rationale\":\"r\"}],\"missing_concepts\":[]}" }]
        });
        let p = parse_response(&ok).unwrap();
        assert_eq!(p.proposals[0].query, "implies(owf, X)");
        let refused = json!({ "stop_reason": "refusal", "stop_details": { "category": "cyber" }, "content": [] });
        assert!(matches!(parse_response(&refused), Err(OracleError::Refused(c)) if c == "cyber"));
        assert!(matches!(
            parse_response(&json!({"stop_reason":"max_tokens","content":[]})),
            Err(OracleError::Truncated)
        ));
    }

    #[test]
    fn request_shape() {
        let o = Oracle {
            credential: Credential::ApiKey("k".into()),
            model: DEFAULT_MODEL.into(),
            url: API_URL.into(),
            agent: ureq::Agent::new_with_defaults(),
        };
        let b = o.request_body("q", "vocab");
        assert_eq!(b["model"], "claude-opus-5-5");
        assert_eq!(b["output_config"]["format"]["type"], "json_schema");
        assert_eq!(b["fallbacks"], "default");
        assert!(b.get("thinking").is_none() && b.get("temperature").is_none());
    }
}
