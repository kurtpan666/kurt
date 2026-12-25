//! Opens PDF files, also those whose list of contents is damaged.

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::LazyLock;

use lopdf::{Document, Error};
use regex::bytes::Regex;

const LOCKED: &str = "the file is locked with a password";

fn load(pdf: &[u8]) -> Result<Document, String> {
    let read = || -> Result<Document, String> {
        let damaged = |e: Error| match e {
            Error::Decryption(_) | Error::InvalidPassword => LOCKED.to_string(),
            Error::Unimplemented(what) => format!("the file needs {what} that Kurt does not know"),
            _ => "the file is damaged".to_string(),
        };
        let mut doc = Document::load_mem(pdf).map_err(damaged)?;
        if doc.is_encrypted() {
            doc.decrypt("").map_err(|_| LOCKED.to_string())?;
        }
        if doc.get_pages().is_empty() { Err("the file has no pages".into()) } else { Ok(doc) }
    };
    // Damaged files make the parser stumble, not the program.
    catch_unwind(AssertUnwindSafe(read)).unwrap_or_else(|_| Err("the file is damaged".into()))
}

/// The file with a new list of its objects at the end, from where they are.
fn listed_anew(pdf: &[u8]) -> Option<Vec<u8>> {
    static OBJECT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?-u)(?:^|\s)(\d{1,8})\s+(\d{1,5})\s+obj\b").expect("valid regex"));
    static ROOT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?-u)/Root\s+(\d{1,8})\s+(\d{1,5})\s+R\b").expect("valid regex"));
    static CATALOG: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?-u)(\d{1,8})\s+(\d{1,5})\s+obj\s*<<[^>]{0,2000}/Type\s*/Catalog\b").expect("valid regex")
    });
    let number = |c: &regex::bytes::Captures<'_>, i: usize| std::str::from_utf8(&c[i]).ok()?.parse::<u32>().ok();
    let root = ROOT.captures_iter(pdf).last().or_else(|| CATALOG.captures_iter(pdf).last())?;
    let (root, generation) = (number(&root, 1)?, number(&root, 2)?);
    // What comes later replaces what was there before.
    let mut objects: BTreeMap<u32, (usize, u32)> = BTreeMap::new();
    for c in OBJECT.captures_iter(pdf) {
        if let (Some(at), Some(n), Some(g)) = (c.get(1), number(&c, 1), number(&c, 2)) {
            objects.insert(n, (at.start(), g));
        }
    }
    let size = objects.last_key_value()?.0 + 1;
    let mut out = pdf.to_vec();
    out.push(b'\n');
    let at = out.len();
    let mut list = String::from("xref\n");
    for (n, (offset, g)) in &objects {
        list.push_str(&format!("{n} 1\n{offset:010} {g:05} n \n"));
    }
    list.push_str(&format!("trailer\n<< /Size {size} /Root {root} {generation} R >>\nstartxref\n{at}\n%%EOF\n"));
    out.extend(list.into_bytes());
    Some(out)
}

/// Opens a PDF file. The error says in a few words what is wrong with it.
pub fn open(pdf: &[u8]) -> Result<Document, String> {
    const END: &[u8] = b"%%EOF";
    let e = match load(pdf) {
        Ok(doc) => return Ok(doc),
        Err(e) if e == LOCKED => return Err(e),
        Err(e) => e,
    };
    let end = pdf.windows(END.len()).rposition(|w| w == END).map(|i| i + END.len());
    // Something may follow the end of the file.
    if let Some(n) = end.filter(|n| *n < pdf.len())
        && let Ok(doc) = load(&pdf[..n])
    {
        return Ok(doc);
    }
    if let Some(doc) = listed_anew(pdf).and_then(|b| load(&b).ok()) {
        return Ok(doc);
    }
    if end.is_none_or(|n| pdf.len() - n > 4096) {
        return Err("the file ends too early; it may not have been downloaded completely".into());
    }
    Err(e)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAPER: &[u8] = include_bytes!("../../../examples/desk/paper.pdf");

    #[test]
    fn files_in_a_poor_state() {
        let pages = |b: &[u8]| open(b).map(|d| d.get_pages().len());
        assert_eq!(pages(PAPER), Ok(3));
        let mut longer = PAPER.to_vec();
        longer.extend([b'\n'; 3000]);
        assert_eq!(pages(&longer), Ok(3));
        // The place of the list of objects is wrong, or the list is gone.
        let at = PAPER.windows(9).rposition(|w| w == b"startxref").unwrap();
        let mut wrong = PAPER[..at].to_vec();
        wrong.extend(b"startxref\n12345\n%%EOF\n");
        assert_eq!(pages(&wrong), Ok(3));
        assert!(pages(&PAPER[..PAPER.len() / 2]).unwrap_err().contains("ends too early"));
        assert!(pages(b"%PDF-1.5\n%%EOF").is_err());
    }
}
