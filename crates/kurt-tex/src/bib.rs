//! BibTeX files.

use std::collections::HashMap;

use serde::Serialize;

use crate::detex::{Context, detex};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct BibItem {
    pub key: String,
    /// A one-line citation.
    pub text: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub entry_type: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub authors: Vec<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub year: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub venue: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub url: String,
    /// 1-based line of the entry in its file.
    #[serde(skip_serializing_if = "is_zero")]
    pub line: u32,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// "Last, First" or "First Last" to "First Last".
fn person(name: &str) -> String {
    let name = name.trim();
    match name.split_once(',') {
        Some((last, first)) => format!("{} {}", first.trim(), last.trim()).trim().to_string(),
        None => name.to_string(),
    }
}

fn surname(name: &str) -> &str {
    name.rsplit(' ').next().unwrap_or(name)
}

/// Parses a `.bib` file. Malformed entries are skipped.
pub fn parse(src: &str) -> Vec<BibItem> {
    let b = src.as_bytes();
    let n = b.len();
    let ctx = Context::default();
    let mut strings: HashMap<String, String> = HashMap::new();
    for (k, v) in [
        ("jan", "January"),
        ("feb", "February"),
        ("mar", "March"),
        ("apr", "April"),
        ("may", "May"),
        ("jun", "June"),
        ("jul", "July"),
        ("aug", "August"),
        ("sep", "September"),
        ("oct", "October"),
        ("nov", "November"),
        ("dec", "December"),
    ] {
        strings.insert(k.into(), v.into());
    }
    let mut out = Vec::new();
    let mut i = 0;
    let mut line = 1u32;
    while i < n {
        if b[i] == b'\n' {
            line += 1;
        }
        if b[i] != b'@' {
            i += 1;
            continue;
        }
        let entry_line = line;
        let mut j = i + 1;
        while j < n && (b[j].is_ascii_alphabetic()) {
            j += 1;
        }
        let entry_type = src[i + 1..j].to_ascii_lowercase();
        while j < n && b[j].is_ascii_whitespace() {
            j += 1;
        }
        if j >= n || (b[j] != b'{' && b[j] != b'(') {
            i = j.max(i + 1);
            continue;
        }
        let close = if b[j] == b'{' { b'}' } else { b')' };
        // The entry body, respecting nested braces and quotes.
        let body_start = j + 1;
        let mut depth = 0i32;
        let mut k = body_start;
        let mut in_quote = false;
        while k < n {
            match b[k] {
                b'\\' => k += 1,
                b'"' if depth == 0 => in_quote = !in_quote,
                b'{' => depth += 1,
                b'}' if depth > 0 => depth -= 1,
                c if c == close && depth == 0 && !in_quote => break,
                _ => {}
            }
            k += 1;
        }
        let body = &src[body_start..k.min(n)];
        line += src[i..k.min(n)].bytes().filter(|c| *c == b'\n').count() as u32;
        i = (k + 1).min(n);
        if entry_type == "comment" || entry_type == "preamble" {
            continue;
        }
        if entry_type == "string" {
            if let Some((name, value)) = body.split_once('=') {
                let v = field_value(value.trim(), &strings);
                strings.insert(name.trim().to_ascii_lowercase(), v);
            }
            continue;
        }
        let Some((key, fields_src)) = body.split_once(',') else { continue };
        let key = key.trim().to_string();
        if key.is_empty() || key.contains(char::is_whitespace) {
            continue;
        }
        let fields = fields(fields_src, &strings);
        let get = |name: &str| fields.get(name).map(|v| detex(v, &ctx).replace('\n', " ")).unwrap_or_default();
        let authors: Vec<String> = {
            let raw = fields.get("author").or_else(|| fields.get("editor")).cloned().unwrap_or_default();
            let clean = detex(&raw, &ctx).replace('\n', " ");
            clean.split(" and ").map(person).filter(|a| !a.is_empty()).collect()
        };
        let title = get("title");
        let year = {
            let y = get("year");
            if y.is_empty() { get("date").chars().take(4).collect() } else { y }
        };
        let venue = ["booktitle", "journal", "journaltitle", "howpublished", "school", "institution", "publisher"]
            .iter()
            .map(|f| get(f))
            .find(|v| !v.is_empty())
            .unwrap_or_default();
        let url = {
            let u = get("url");
            if !u.is_empty() {
                u
            } else if let Some(d) = fields.get("doi") {
                format!("https://doi.org/{}", d.trim())
            } else if let Some(e) = fields.get("eprint") {
                let e = e.trim();
                if fields.get("archiveprefix").is_some_and(|p| p.to_lowercase().contains("arxiv")) {
                    format!("https://arxiv.org/abs/{e}")
                } else {
                    e.to_string()
                }
            } else {
                String::new()
            }
        };
        let who = match authors.len() {
            0 => String::new(),
            1 => authors[0].clone(),
            2 => format!("{} and {}", authors[0], authors[1]),
            _ => format!("{} et al.", surname(&authors[0])),
        };
        let mut text = String::new();
        for part in [who.as_str(), title.as_str(), venue.as_str(), year.as_str()] {
            if part.is_empty() {
                continue;
            }
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(part.trim_end_matches('.'));
            text.push('.');
        }
        out.push(BibItem { key, text, entry_type, title, authors, year, venue, url, line: entry_line });
    }
    out
}

fn fields(src: &str, strings: &HashMap<String, String>) -> HashMap<String, String> {
    let b = src.as_bytes();
    let n = b.len();
    let mut out = HashMap::new();
    let mut i = 0;
    while i < n {
        while i < n && (b[i].is_ascii_whitespace() || b[i] == b',') {
            i += 1;
        }
        let name_start = i;
        while i < n && b[i] != b'=' && b[i] != b',' {
            i += 1;
        }
        if i >= n || b[i] != b'=' {
            continue;
        }
        let name = src[name_start..i].trim().to_ascii_lowercase();
        i += 1;
        // The value runs to the next top-level comma.
        let value_start = i;
        let mut depth = 0i32;
        let mut in_quote = false;
        while i < n {
            match b[i] {
                b'\\' => i += 1,
                b'"' if depth == 0 => in_quote = !in_quote,
                b'{' => depth += 1,
                b'}' => depth -= 1,
                b',' if depth <= 0 && !in_quote => break,
                _ => {}
            }
            i += 1;
        }
        let value = field_value(src[value_start..i.min(n)].trim(), strings);
        if !name.is_empty() {
            out.insert(name, value);
        }
    }
    out
}

/// `{...}`, `"..."`, a number or a string name, joined with `#`.
fn field_value(raw: &str, strings: &HashMap<String, String>) -> String {
    let mut out = String::new();
    let mut depth = 0i32;
    let mut in_quote = false;
    let mut part = String::new();
    let flush = |part: &mut String, out: &mut String| {
        let p = part.trim();
        if p.is_empty() {
            return;
        }
        let v = if (p.starts_with('{') && p.ends_with('}')) || (p.starts_with('"') && p.ends_with('"') && p.len() >= 2)
        {
            p[1..p.len() - 1].to_string()
        } else {
            strings.get(&p.to_ascii_lowercase()).cloned().unwrap_or_else(|| p.to_string())
        };
        out.push_str(&v);
        part.clear();
    };
    for ch in raw.chars() {
        match ch {
            '{' => depth += 1,
            '}' => depth -= 1,
            '"' if depth == 0 => in_quote = !in_quote,
            '#' if depth == 0 && !in_quote => {
                flush(&mut part, &mut out);
                continue;
            }
            _ => {}
        }
        part.push(ch);
    }
    flush(&mut part, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries() {
        let src = r#"
@string{crypto = "CRYPTO"}
% a comment
@inproceedings{IR89,
  author = {Impagliazzo, Russell and Rudich, Steven},
  title = "Limits on the Provable Consequences of {One-Way} Permutations",
  booktitle = crypto # " '88",
  year = 1989,
  doi = {10.1145/73007.73012}
}
@article{GGM86, author={Oded Goldreich and Shafi Goldwasser and Silvio Micali},
  title={How to construct random functions}, journal={J. ACM}, year={1986}}
@misc{broken
"#;
        let items = parse(src);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].key, "IR89");
        assert_eq!(items[0].authors, vec!["Russell Impagliazzo", "Steven Rudich"]);
        assert_eq!(items[0].venue, "CRYPTO '88");
        assert_eq!(items[0].year, "1989");
        assert_eq!(items[0].url, "https://doi.org/10.1145/73007.73012");
        assert_eq!(items[0].line, 4);
        assert_eq!(
            items[0].text,
            "Russell Impagliazzo and Steven Rudich. Limits on the Provable Consequences of One-Way Permutations. CRYPTO '88. 1989."
        );
        assert_eq!(items[1].text, "Goldreich et al. How to construct random functions. J. ACM. 1986.");
    }
}
