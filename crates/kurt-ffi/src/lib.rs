//! # kurt-ffi
//!
//! The C interface to [`kurt_engine::Engine`], declared in
//! `include/kurt.h`. The macOS application links the static library this
//! crate builds and calls it from Swift.
//!
//! Panics never cross the boundary: a request that panics is answered with
//! status 500.

use std::ffi::{CStr, CString, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::ptr;
use std::time::Duration;

use kurt_engine::{Config, Engine, Reply};
use serde::Deserialize;

/// An open engine, opaque to C.
#[derive(Debug)]
pub struct KurtEngine(Engine);

#[repr(C)]
#[derive(Debug)]
pub struct KurtResponse {
    pub status: u16,
    pub headers: *mut c_char,
    pub body: *mut u8,
    pub body_len: usize,
}

#[derive(Debug, Deserialize)]
struct OpenConfig {
    data_dir: PathBuf,
    workspace: PathBuf,
    #[serde(default)]
    kb_extra: Option<PathBuf>,
    #[serde(default)]
    corpus_url: Option<String>,
    #[serde(default)]
    snark_express_api: Option<String>,
    #[serde(default)]
    fetch_timeout_secs: Option<u64>,
}

impl OpenConfig {
    fn into_config(self) -> Config {
        let mut c = Config::new(self.data_dir);
        c.workspace = self.workspace;
        c.kb_extra = self.kb_extra;
        if let Some(u) = self.corpus_url {
            c.corpus_url = u;
        }
        if self.snark_express_api.is_some() {
            c.snark_express_api = self.snark_express_api;
        }
        if let Some(t) = self.fetch_timeout_secs {
            c.fetch_timeout = Duration::from_secs(t.max(1));
        }
        c
    }
}

/// Opens an engine from a JSON configuration.
pub fn open(config_json: &str) -> Result<Engine, String> {
    let cfg: OpenConfig = serde_json::from_str(config_json).map_err(|e| format!("bad configuration: {e}"))?;
    Engine::open(cfg.into_config()).map_err(|e| format!("{e:#}"))
}

fn c_string(s: String) -> *mut c_char {
    // Interior NULs cannot be represented; they never occur in messages or
    // header JSON, but drop them rather than fail.
    CString::new(s.replace('\0', "")).map(CString::into_raw).unwrap_or(ptr::null_mut())
}

fn into_response(reply: Reply) -> KurtResponse {
    let headers: serde_json::Map<String, serde_json::Value> =
        reply.headers.into_iter().map(|(k, v)| (k, serde_json::Value::String(v))).collect();
    let mut body = reply.body.into_boxed_slice();
    let body_len = body.len();
    let body_ptr = if body_len == 0 { ptr::null_mut() } else { body.as_mut_ptr() };
    std::mem::forget(body);
    KurtResponse {
        status: reply.status,
        headers: c_string(serde_json::Value::Object(headers).to_string()),
        body: body_ptr,
        body_len,
    }
}

fn error_response(status: u16, message: &str) -> KurtResponse {
    into_response(Reply {
        status,
        headers: vec![("content-type".into(), "application/json".into())],
        body: serde_json::json!({ "error": message }).to_string().into_bytes(),
    })
}

/// # Safety
/// `ptr` must be NULL or a valid NUL-terminated string.
unsafe fn str_arg<'a>(ptr: *const c_char) -> Option<&'a str> {
    if ptr.is_null() {
        return None;
    }
    // SAFETY: the caller promises a valid C string.
    unsafe { CStr::from_ptr(ptr) }.to_str().ok()
}

/// # Safety
/// `config_json` must be a valid NUL-terminated string; `error` must be NULL
/// or point to writable storage for one pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kurt_engine_open(config_json: *const c_char, error: *mut *mut c_char) -> *mut KurtEngine {
    // SAFETY: forwarded from the caller.
    let config = unsafe { str_arg(config_json) };
    let result = catch_unwind(|| match config {
        Some(c) => open(c),
        None => Err("the configuration is not UTF-8".to_string()),
    })
    .unwrap_or_else(|_| Err("the engine panicked while opening".to_string()));
    match result {
        Ok(engine) => Box::into_raw(Box::new(KurtEngine(engine))),
        Err(message) => {
            if !error.is_null() {
                // SAFETY: the caller promises writable storage.
                unsafe { *error = c_string(message) };
            }
            ptr::null_mut()
        }
    }
}

/// # Safety
/// `engine` must come from `kurt_engine_open` and not be closed; `method`
/// and `uri` must be valid C strings, `headers_json` NULL or a valid C
/// string, and `body` valid for `body_len` bytes (or NULL when 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kurt_engine_request(
    engine: *const KurtEngine,
    method: *const c_char,
    uri: *const c_char,
    headers_json: *const c_char,
    body: *const u8,
    body_len: usize,
) -> KurtResponse {
    if engine.is_null() {
        return error_response(500, "no engine");
    }
    // SAFETY: forwarded from the caller.
    let (method, uri, headers) = unsafe { (str_arg(method), str_arg(uri), str_arg(headers_json)) };
    let (Some(method), Some(uri)) = (method, uri) else {
        return error_response(400, "the method and the address must be UTF-8");
    };
    let headers: Vec<(String, String)> = match headers {
        None | Some("") => Vec::new(),
        Some(h) => match serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(h) {
            Ok(m) => m.into_iter().filter_map(|(k, v)| v.as_str().map(|v| (k, v.to_string()))).collect(),
            Err(e) => return error_response(400, &format!("bad headers: {e}")),
        },
    };
    let body = if body.is_null() || body_len == 0 {
        Vec::new()
    } else {
        // SAFETY: the caller promises `body_len` readable bytes.
        unsafe { std::slice::from_raw_parts(body, body_len) }.to_vec()
    };
    // SAFETY: the caller promises a live engine.
    let engine = unsafe { &*engine };
    match catch_unwind(AssertUnwindSafe(|| engine.0.request(method, uri, &headers, body))) {
        Ok(reply) => into_response(reply),
        Err(_) => error_response(500, "the engine panicked on this request"),
    }
}

/// # Safety
/// `response` must come from `kurt_engine_request` and be freed once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kurt_response_free(response: KurtResponse) {
    // SAFETY: the pointers were made by `into_response` and are freed once.
    unsafe {
        kurt_string_free(response.headers);
        if !response.body.is_null() {
            drop(Box::from_raw(ptr::slice_from_raw_parts_mut(response.body, response.body_len)));
        }
    }
}

/// # Safety
/// `engine` must come from `kurt_engine_open` and be closed once, after
/// every request on it has returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kurt_engine_close(engine: *mut KurtEngine) {
    if !engine.is_null() {
        // SAFETY: made by `Box::into_raw` in `kurt_engine_open`.
        let engine = unsafe { Box::from_raw(engine) };
        // Dropping a runtime waits for its blocking tasks; do it aside.
        std::thread::spawn(move || drop(engine));
    }
}

/// # Safety
/// `s` must be NULL or come from this library, and be freed once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kurt_string_free(s: *mut c_char) {
    if !s.is_null() {
        // SAFETY: made by `CString::into_raw`.
        drop(unsafe { CString::from_raw(s) });
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn kurt_version() -> *const c_char {
    static VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), "\0");
    VERSION.as_ptr().cast()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn requests_cross_the_boundary() {
        let dir = tempfile::tempdir().unwrap();
        let config = serde_json::json!({
            "data_dir": dir.path().join("data"),
            "workspace": dir.path().join("papers"),
        })
        .to_string();
        let config = CString::new(config).unwrap();
        let mut error: *mut c_char = ptr::null_mut();
        unsafe {
            let engine = kurt_engine_open(config.as_ptr(), &mut error);
            assert!(!engine.is_null());
            let method = CString::new("PUT").unwrap();
            let uri = CString::new("/api/fs/write?path=a.tex").unwrap();
            let text = b"\\\\section{A}";
            let r = kurt_engine_request(engine, method.as_ptr(), uri.as_ptr(), ptr::null(), text.as_ptr(), text.len());
            assert_eq!(r.status, 200);
            kurt_response_free(r);

            let method = CString::new("GET").unwrap();
            let uri = CString::new("/api/fs/read?path=a.tex").unwrap();
            let r = kurt_engine_request(engine, method.as_ptr(), uri.as_ptr(), ptr::null(), ptr::null(), 0);
            assert_eq!(r.status, 200);
            assert_eq!(std::slice::from_raw_parts(r.body, r.body_len), text);
            let headers = CStr::from_ptr(r.headers).to_str().unwrap();
            assert!(headers.contains("x-kurt-version"), "{headers}");
            kurt_response_free(r);

            let uri = CString::new("/api/status").unwrap();
            let h = CString::new(r#"{"accept":"application/json"}"#).unwrap();
            let r = kurt_engine_request(engine, method.as_ptr(), uri.as_ptr(), h.as_ptr(), ptr::null(), 0);
            let v: serde_json::Value = serde_json::from_slice(std::slice::from_raw_parts(r.body, r.body_len)).unwrap();
            assert_eq!(v["workspace"]["name"], "papers");
            kurt_response_free(r);
            kurt_engine_close(engine);
        }

        let bad = CString::new("{}").unwrap();
        unsafe {
            let engine = kurt_engine_open(bad.as_ptr(), &mut error);
            assert!(engine.is_null());
            assert!(CStr::from_ptr(error).to_str().unwrap().contains("configuration"));
            kurt_string_free(error);
            assert_eq!(CStr::from_ptr(kurt_version()).to_str().unwrap(), env!("CARGO_PKG_VERSION"));
        }
    }
}
