//! PDF text extraction.
//!
//! Poppler's `pdftotext` is preferred: it is robust, fast and keeps reading
//! order for multi-column layouts. Without it, the pure-Rust `pdf-extract`
//! crate is used (guarded against panics on malformed files). The browser
//! can also send text extracted by PDF.js, see [`ExtractedText::from_pages`].

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::Serialize;

#[derive(Clone, Debug, Default, Serialize)]
pub struct PdfMeta {
    pub title: Option<String>,
    /// The title as typeset: the largest type at the top of the first page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heading: Option<String>,
    pub author: Option<String>,
    pub pages: Option<usize>,
    pub producer: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ExtractedText {
    pub pages: Vec<String>,
    pub method: String,
    pub meta: PdfMeta,
}

impl ExtractedText {
    pub fn from_pages(pages: Vec<String>, method: &str) -> ExtractedText {
        ExtractedText { pages, method: method.to_string(), meta: PdfMeta::default() }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ExtractError {
    #[error("not a PDF file")]
    NotPdf,
    #[error("no text could be extracted (scanned PDF?)")]
    NoText,
    #[error("PDF extraction failed: {0}")]
    Failed(String),
}

const TIMEOUT: Duration = Duration::from_secs(60);

/// Extracts per-page text from PDF bytes.
pub fn extract(pdf: &[u8]) -> Result<ExtractedText, ExtractError> {
    if !pdf.starts_with(b"%PDF") {
        return Err(ExtractError::NotPdf);
    }
    let mut errors = Vec::new();
    match pdftotext(pdf) {
        Ok(Some(mut t)) => {
            if t.pages.iter().any(|p| !p.trim().is_empty()) {
                let heading = t.meta.heading.take();
                t.meta = pdfinfo(pdf).unwrap_or_default();
                t.meta.heading = heading;
                return Ok(t);
            }
            errors.push("pdftotext produced no text".to_string());
        }
        Ok(None) => {}
        Err(e) => errors.push(e),
    }
    #[cfg(feature = "pdf-extract")]
    {
        let bytes = pdf.to_vec();
        let res = std::panic::catch_unwind(move || pdf_extract::extract_text_from_mem_by_pages(&bytes));
        match res {
            Ok(Ok(pages)) if pages.iter().any(|p| !p.trim().is_empty()) => {
                let meta = std::panic::catch_unwind(|| lopdf_meta(pdf)).ok().flatten().unwrap_or_default();
                return Ok(ExtractedText { pages, method: "pdf-extract".into(), meta });
            }
            Ok(Ok(_)) => errors.push("pdf-extract produced no text".into()),
            Ok(Err(e)) => errors.push(format!("pdf-extract: {e}")),
            Err(_) => errors.push("pdf-extract panicked on this file".into()),
        }
    }
    if errors.is_empty() { Err(ExtractError::NoText) } else { Err(ExtractError::Failed(errors.join("; "))) }
}

/// Reads the document information dictionary with lopdf.
#[cfg(feature = "pdf-extract")]
fn lopdf_meta(pdf: &[u8]) -> Option<PdfMeta> {
    let doc = lopdf::Document::load_mem(pdf).ok()?;
    let info = doc.trailer.get(b"Info").ok()?;
    let dict = match info.as_reference() {
        Ok(id) => doc.get_dictionary(id).ok()?,
        Err(_) => info.as_dict().ok()?,
    };
    let text = |key: &[u8]| -> Option<String> {
        let raw = dict.get(key).ok()?.as_str().ok()?;
        let s = decode_pdf_string(raw);
        let s = s.trim();
        (!s.is_empty()).then(|| s.to_string())
    };
    Some(PdfMeta {
        title: text(b"Title"),
        author: text(b"Author"),
        pages: Some(doc.get_pages().len()),
        producer: text(b"Producer"),
        heading: None,
    })
}

/// PDF text strings are UTF-16BE with a byte-order mark, or PDFDocEncoding
/// (Latin-1 for the printable range).
pub fn decode_pdf_string(raw: &[u8]) -> String {
    if raw.len() >= 2 && raw[0] == 0xFE && raw[1] == 0xFF {
        let units: Vec<u16> = raw[2..].as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes(*c)).collect();
        return String::from_utf16_lossy(&units);
    }
    if let Ok(s) = std::str::from_utf8(raw) {
        return s.to_string();
    }
    raw.iter().map(|&b| b as char).collect()
}

/// Whether Poppler's command-line tools are available.
pub fn has_pdftotext() -> bool {
    which("pdftotext").is_some()
}

fn which(bin: &str) -> Option<std::path::PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|d| d.join(bin)).find(|p| p.is_file())
}

fn run_with_timeout(mut cmd: Command) -> Result<Vec<u8>, String> {
    let mut child = cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    let mut stdout = child.stdout.take().ok_or("no stdout")?;
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = std::io::Read::read_to_end(&mut stdout, &mut buf);
        buf
    });
    let start = Instant::now();
    loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) => {
                let out = reader.join().map_err(|_| "reader thread failed")?;
                if !status.success() {
                    return Err(format!("exited with {status}"));
                }
                return Ok(out);
            }
            None if start.elapsed() > TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("timed out".into());
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

fn temp_pdf(pdf: &[u8]) -> Result<tempfile::NamedTempFile, String> {
    let mut f = tempfile::Builder::new().suffix(".pdf").tempfile().map_err(|e| e.to_string())?;
    f.write_all(pdf).map_err(|e| e.to_string())?;
    f.flush().map_err(|e| e.to_string())?;
    Ok(f)
}

fn pdftotext(pdf: &[u8]) -> Result<Option<ExtractedText>, String> {
    let Some(bin) = which("pdftotext") else {
        return Ok(None);
    };
    let f = temp_pdf(pdf)?;
    // Word boxes first: they keep sub- and superscripts and the title.
    let mut cmd = Command::new(&bin);
    cmd.arg("-enc").arg("UTF-8").arg("-bbox-layout").arg(f.path()).arg("-");
    if let Ok(out) = run_with_timeout(cmd)
        && let Some(layout) = crate::layout::from_bbox(&String::from_utf8_lossy(&out))
        && layout.pages.iter().any(|p| !p.trim().is_empty())
    {
        let meta = PdfMeta { heading: layout.title, ..PdfMeta::default() };
        return Ok(Some(ExtractedText { pages: layout.pages, method: "pdftotext".into(), meta }));
    }
    let mut cmd = Command::new(bin);
    cmd.arg("-enc").arg("UTF-8").arg("-eol").arg("unix").arg(f.path()).arg("-");
    let out = run_with_timeout(cmd).map_err(|e| format!("pdftotext: {e}"))?;
    let text = String::from_utf8_lossy(&out).into_owned();
    let mut pages: Vec<String> = text.split('\u{000C}').map(str::to_string).collect();
    if pages.last().is_some_and(|p| p.trim().is_empty()) {
        pages.pop();
    }
    Ok(Some(ExtractedText { pages, method: "pdftotext".into(), meta: PdfMeta::default() }))
}

fn pdfinfo(pdf: &[u8]) -> Option<PdfMeta> {
    let bin = which("pdfinfo")?;
    let f = temp_pdf(pdf).ok()?;
    let mut cmd = Command::new(bin);
    cmd.arg("-enc").arg("UTF-8").arg(f.path());
    let out = run_with_timeout(cmd).ok()?;
    Some(parse_pdfinfo(&String::from_utf8_lossy(&out)))
}

fn parse_pdfinfo(s: &str) -> PdfMeta {
    let mut m = PdfMeta::default();
    for line in s.lines() {
        let Some((k, v)) = line.split_once(':') else { continue };
        let v = v.trim();
        if v.is_empty() {
            continue;
        }
        match k.trim() {
            "Title" => m.title = Some(v.to_string()),
            "Author" => m.author = Some(v.to_string()),
            "Pages" => m.pages = v.parse().ok(),
            "Producer" => m.producer = Some(v.to_string()),
            _ => {}
        }
    }
    m
}

/// Reads a PDF file from disk and extracts it.
pub fn extract_file(path: &Path) -> Result<(Vec<u8>, ExtractedText), ExtractError> {
    let bytes = std::fs::read(path).map_err(|e| ExtractError::Failed(e.to_string()))?;
    let t = extract(&bytes)?;
    Ok((bytes, t))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pdfinfo_parsing() {
        let m = parse_pdfinfo("Title:          A Paper\nAuthor:  \nPages:          12\n");
        assert_eq!(m.title.as_deref(), Some("A Paper"));
        assert_eq!(m.author, None);
        assert_eq!(m.pages, Some(12));
    }

    #[test]
    fn decodes_pdf_strings() {
        assert_eq!(decode_pdf_string(&[0xFE, 0xFF, 0x00, 0x4B, 0x00, 0xFC]), "Kü");
        assert_eq!(decode_pdf_string(b"Kurt"), "Kurt");
    }

    #[test]
    fn rejects_non_pdf() {
        assert!(matches!(extract(b"hello"), Err(ExtractError::NotPdf)));
    }
}
