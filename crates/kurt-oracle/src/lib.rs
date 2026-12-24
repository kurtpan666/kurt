//! # kurt-oracle
//!
//! What Kurt asks Claude, if the person who uses it wants that. Kurt works
//! without it, and says what came from it.
//!
//! [`Oracle::propose`] turns a question into Kurt Logic queries and
//! hypotheses. A proposal is never trusted: each one is parsed, run by the
//! engine and its answers checked by the kernel; one that does not parse or
//! yields nothing is shown as an unverified suggestion.
//!
//! [`explain`] has Claude write an explanation of the main proof of a paper,
//! and then go through it against the paper. No kernel can check that, so
//! the result says at its head who wrote it and that nobody has checked it.
//!
//! Requests go to the Claude API with the official client. They are paid for
//! by the owner of the key or login, which comes from the environment, from
//! `ant auth login`, or from the person (see [`Access`]).

pub mod explain;
pub mod price;

use anthropic::credentials::profiles::ConfigDir;
use anthropic::error::{ApiErrorKind, ErrorEvent};
use anthropic::types::beta::messages::{
    BetaEffortLevel, BetaFallbacksParam, BetaIterationsUsageItem, BetaJsonOutputFormat, BetaMessage, BetaMessageParam,
    BetaOutputConfig, BetaStopReason, MessageCreateParams,
};
use anthropic::{Client, ClientBuilder};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::price::Bill;

/// The model that turns questions into queries.
pub const DEFAULT_MODEL: &str = "claude-opus-5-5";
/// A request that the model's safeguards decline by mistake, as they do now
/// and then with cryptanalysis, is given to another model.
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";

/// How Kurt gets to Claude.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "name", rename_all = "snake_case")]
pub enum Access {
    /// With a key that the person gave to Kurt.
    Key,
    /// With the key or token in this environment variable.
    Variable(String),
    /// With the login that Anthropic's own tool keeps (`ant auth login`).
    Login(String),
}

#[derive(Clone, Debug)]
pub struct Oracle {
    client: Client,
    pub access: Access,
    /// The model that `KURT_ORACLE_MODEL` names, in place of the usual ones.
    model: Option<String>,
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
    #[error("Kurt has no access to Claude")]
    NotConfigured,
    /// The key or login does not work.
    #[error("Anthropic does not accept the key or login: {0}")]
    Access(String),
    #[error("no connection to Anthropic: {0}")]
    Connection(String),
    #[error("Anthropic's API is busy; try again in a few minutes ({0})")]
    Busy(String),
    #[error("Anthropic's API answered: {0}")]
    Api(String),
    #[error("Claude declined to answer ({0}); that happens now and then with cryptanalysis")]
    Refused(String),
    #[error("Claude's answer was too long and is cut off")]
    Truncated,
    #[error("Claude's answer could not be read: {0}")]
    Format(String),
    /// Of a paper that cannot be explained.
    #[error("{0}")]
    Unsuitable(String),
    /// The paper is longer than it looked.
    #[error("it could cost up to {most:.2} US dollars, more than Kurt had estimated: the paper has {tokens} tokens")]
    Dearer { tokens: i64, most: f64 },
    #[error("stopped")]
    Stopped,
}

/// What the API said, without the technical head of its messages.
fn said(message: Option<&str>, all: &dyn std::fmt::Display) -> String {
    message.map(|m| m.trim().trim_end_matches('.').to_string()).unwrap_or_else(|| all.to_string())
}

impl From<anthropic::Error> for OracleError {
    fn from(e: anthropic::Error) -> OracleError {
        match &e {
            anthropic::Error::Api(a) => {
                let said = said(a.message(), a);
                match a.kind() {
                    ApiErrorKind::Authentication | ApiErrorKind::PermissionDenied => OracleError::Access(said),
                    ApiErrorKind::RateLimit | ApiErrorKind::Overloaded | ApiErrorKind::ServiceUnavailable => {
                        OracleError::Busy(said)
                    }
                    _ => OracleError::Api(said),
                }
            }
            anthropic::Error::Event(a) => busy_or_not(a),
            anthropic::Error::Request(anthropic::error::RequestError::Credentials(c)) => {
                OracleError::Access(c.to_string())
            }
            anthropic::Error::Timeout(_) | anthropic::Error::Connection(_) => OracleError::Connection(e.to_string()),
            anthropic::Error::Config(c) => OracleError::Access(c.to_string()),
            _ => OracleError::Format(e.to_string()),
        }
    }
}

fn busy_or_not(e: &ErrorEvent) -> OracleError {
    let said = said(e.message(), e);
    match e.kind() {
        ApiErrorKind::RateLimit | ApiErrorKind::Overloaded => OracleError::Busy(said),
        _ => OracleError::Api(said),
    }
}

impl From<anthropic::CallError> for OracleError {
    fn from(e: anthropic::CallError) -> OracleError {
        anthropic::Error::from(e).into()
    }
}

impl From<anthropic::error::StreamError> for OracleError {
    fn from(e: anthropic::error::StreamError) -> OracleError {
        anthropic::Error::from(e).into()
    }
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

/// What the environment offers for access: a variable, or a login of `ant`.
fn offered(variable: impl Fn(&str) -> Option<String>, dir: Option<ConfigDir>) -> Option<Access> {
    for name in ["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_FEDERATION_RULE_ID"] {
        if variable(name).is_some() {
            return Some(Access::Variable(name.to_string()));
        }
    }
    if let Some(name) = variable("ANTHROPIC_PROFILE") {
        return Some(Access::Login(name));
    }
    let dir = dir?;
    let name = dir.active_profile().ok()?;
    dir.load(&name).ok()?;
    Some(Access::Login(name))
}

fn variable(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

impl Oracle {
    fn new(builder: ClientBuilder, access: Access) -> Result<Oracle, OracleError> {
        // The client asks the program for the cryptography behind TLS: the
        // same that Kurt uses for the library. `ring` counts as deprecated in
        // newer versions of rustls, for want of post-quantum key exchange.
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        let client = builder.max_retries(4).build().map_err(anthropic::Error::from)?;
        Ok(Oracle { client, access, model: variable("KURT_ORACLE_MODEL") })
    }

    /// With what the environment offers: a key or token in
    /// `ANTHROPIC_API_KEY` or `ANTHROPIC_AUTH_TOKEN`, or the login that
    /// `ant auth login` keeps. Also reads `ANTHROPIC_BASE_URL`.
    pub fn from_env() -> Option<Oracle> {
        let access = offered(variable, ConfigDir::from_env().ok())?;
        Oracle::new(ClientBuilder::from_env(), access).ok()
    }

    /// With a key that the person gave.
    pub fn with_key(key: &str) -> Result<Oracle, OracleError> {
        Oracle::new(ClientBuilder::from_env().api_key(key.trim()), Access::Key)
    }

    /// With a client of its own, as in tests.
    pub fn with_client(client: Client) -> Oracle {
        Oracle { client, access: Access::Key, model: None }
    }

    /// The model that answers questions.
    pub fn model(&self) -> &str {
        self.model.as_deref().unwrap_or(DEFAULT_MODEL)
    }

    pub fn describe(&self) -> Value {
        json!({ "model": self.model(), "trusted": false })
    }

    /// Whether the key or login is accepted, and for the model that explains.
    /// Costs nothing.
    pub async fn check(&self) -> Result<(), OracleError> {
        self.client.models().retrieve(self.explains()).await?;
        Ok(())
    }

    fn proposing(&self, question: &str, vocabulary: &str) -> MessageCreateParams {
        MessageCreateParams::new(self.model(), [BetaMessageParam::user(question)], 16_000)
            .system(format!("{SYSTEM}\n\n{vocabulary}"))
            .output_config(
                BetaOutputConfig::new().effort(BetaEffortLevel::Medium).format(BetaJsonOutputFormat::new(schema())),
            )
            .add_beta(FALLBACK_BETA)
            .fallbacks(BetaFallbacksParam::Default)
    }

    /// Asks for proposals. `vocabulary` lists predicates and concept ids.
    pub async fn propose(&self, question: &str, vocabulary: &str) -> Result<Proposals, OracleError> {
        let message = self.client.beta().messages().create(self.proposing(question, vocabulary)).await?;
        serde_json::from_str(&whole(&message)?).map_err(|e| OracleError::Format(e.to_string()))
    }
}

/// The text of a message that came to its end.
fn whole(message: &BetaMessage) -> Result<String, OracleError> {
    match message.stop_reason {
        Some(BetaStopReason::Refusal) => Err(refused(message)),
        Some(BetaStopReason::MaxTokens | BetaStopReason::ModelContextWindowExceeded) => Err(OracleError::Truncated),
        Some(BetaStopReason::SchemaEnforcementFailed) => {
            Err(OracleError::Format("it does not have the form that was asked for".into()))
        }
        _ => Ok(message.text()),
    }
}

fn refused(message: &BetaMessage) -> OracleError {
    let details = serde_json::to_value(&message.stop_details).unwrap_or_default();
    OracleError::Refused(details["category"].as_str().unwrap_or("no reason given").to_string())
}

/// What a message cost. Each attempt is paid for: one that was declined on
/// its way, and the one of the model that took over.
fn bill(message: &BetaMessage) -> Bill {
    let mut bill = Bill::default();
    let served = message.model.as_str();
    for item in message.usage.iterations.iter().flatten() {
        match item {
            BetaIterationsUsageItem::Message(u) => {
                let model = u.model.as_ref().map_or(served, |m| m.as_str());
                bill.add(
                    model,
                    [u.input_tokens, u.cache_creation_input_tokens, u.cache_read_input_tokens, u.output_tokens],
                );
            }
            BetaIterationsUsageItem::FallbackMessage(u) => {
                let tokens =
                    [u.input_tokens, u.cache_creation_input_tokens, u.cache_read_input_tokens, u.output_tokens];
                bill.add(u.model.as_str(), tokens);
            }
            _ => {}
        }
    }
    if bill.models.is_empty() {
        let u = &message.usage;
        let cached = |n: Option<i64>| n.unwrap_or_default();
        let tokens =
            [u.input_tokens, cached(u.cache_creation_input_tokens), cached(u.cache_read_input_tokens), u.output_tokens];
        bill.add(served, tokens);
    }
    bill
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn access_is_looked_for_in_the_order_of_the_client() {
        let home = tempfile::tempdir().unwrap();
        let login = || Some(ConfigDir::new(home.path()));
        let nothing = |_: &str| None;
        assert_eq!(offered(nothing, None), None);
        assert_eq!(offered(nothing, login()), None);
        // What `ant auth login` leaves.
        let configs = home.path().join("configs");
        std::fs::create_dir(&configs).unwrap();
        let profile = r#"{ "version": "1.0", "authentication": { "type": "user_oauth" } }"#;
        std::fs::write(configs.join("default.json"), profile).unwrap();
        assert_eq!(offered(nothing, login()), Some(Access::Login("default".into())));
        let named = |name: &str| (name == "ANTHROPIC_PROFILE").then(|| "work".to_string());
        assert_eq!(offered(named, login()), Some(Access::Login("work".into())));
        // A key in the environment comes before a login.
        let key = |name: &str| (name == "ANTHROPIC_API_KEY").then(|| "sk".to_string());
        assert_eq!(offered(key, login()), Some(Access::Variable("ANTHROPIC_API_KEY".into())));
    }

    #[test]
    fn a_key_is_never_shown() {
        let o = Oracle::with_key(" sk-ant-secret ").unwrap();
        assert_eq!(o.access, Access::Key);
        assert!(!format!("{o:?}").contains("secret"));
        assert!(matches!(Oracle::with_key("two\nlines"), Err(OracleError::Access(_))));
    }
}
