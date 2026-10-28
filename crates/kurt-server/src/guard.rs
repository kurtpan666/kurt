//! Request guard for a server that runs local tools.
//!
//! The API can run proof assistants on user-supplied files, and several of
//! them execute code (Isabelle's `ML`, Lean's `#eval`). A web page the user
//! happens to visit must therefore not be able to drive the API:
//!
//! * the `Host` header must name a loopback address, which defeats DNS
//!   rebinding (unless the server was started with `--allow-remote`);
//! * every request that changes state or runs something must carry the
//!   `X-Kurt` header, which a cross-origin page cannot add without a CORS
//!   preflight, and Kurt answers no preflight;
//! * when a browser sends `Origin`, it must be the server's own origin.

use axum::extract::{Request, State};
use axum::http::{Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

#[derive(Clone, Copy, Debug)]
pub struct GuardConfig {
    pub allow_remote: bool,
}

fn loopback_host(host: &str) -> bool {
    let name = if let Some(rest) = host.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        host.rsplit_once(':').map(|(h, _)| h).unwrap_or(host)
    };
    matches!(name, "localhost" | "127.0.0.1" | "::1") || name.starts_with("127.")
}

fn reject(status: StatusCode, msg: &str) -> Response {
    (status, axum::Json(serde_json::json!({ "error": msg }))).into_response()
}

pub async fn guard(State(cfg): State<GuardConfig>, req: Request, next: Next) -> Response {
    let host = req.headers().get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or("").to_string();
    if !cfg.allow_remote && !loopback_host(&host) {
        return reject(StatusCode::FORBIDDEN, "Kurt only answers requests addressed to localhost");
    }
    let mutating = !matches!(*req.method(), Method::GET | Method::HEAD);
    if mutating && req.uri().path().starts_with("/api/") {
        if *req.method() == Method::OPTIONS {
            return reject(StatusCode::FORBIDDEN, "cross-origin requests are not allowed");
        }
        if !req.headers().contains_key("x-kurt") {
            return reject(StatusCode::FORBIDDEN, "missing X-Kurt header");
        }
        if let Some(origin) = req.headers().get(header::ORIGIN).and_then(|o| o.to_str().ok()) {
            let ok = origin == format!("http://{host}") || origin == format!("https://{host}");
            if !ok {
                return reject(StatusCode::FORBIDDEN, "cross-origin requests are not allowed");
            }
        }
    }
    next.run(req).await
}

#[cfg(test)]
mod tests {
    use super::loopback_host;

    #[test]
    fn hosts() {
        assert!(loopback_host("127.0.0.1:7878"));
        assert!(loopback_host("localhost:7878"));
        assert!(loopback_host("[::1]:7878"));
        assert!(loopback_host("localhost"));
        assert!(!loopback_host("evil.example:7878"));
        assert!(!loopback_host("192.168.1.2:7878"));
    }
}
