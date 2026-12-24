//! The bibliography.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reference {
    #[serde(default)]
    pub key: String,
    pub authors: Vec<String>,
    pub title: String,
    pub venue: String,
    pub year: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eprint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arxiv: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Link {
    pub label: String,
    pub href: String,
}

impl Reference {
    /// "Håstad, Impagliazzo, Levin, Luby. Title. Venue, 1999."
    pub fn citation(&self) -> String {
        let surnames: Vec<&str> = self.authors.iter().map(|a| a.rsplit(' ').next().unwrap_or(a)).collect();
        let stop = if self.title.ends_with(['.', '?', '!']) { "" } else { "." };
        let year = self.year.to_string();
        // "STOC 2014" says when.
        let when = if self.venue.contains(&year) { String::new() } else { format!(", {year}") };
        format!("{}. {}{stop} {}{when}.", surnames.join(", "), self.title, self.venue)
    }

    pub fn links(&self) -> Vec<Link> {
        let mut out = Vec::new();
        if let Some(e) = &self.eprint {
            out.push(Link { label: format!("ePrint {e}"), href: format!("https://eprint.iacr.org/{e}") });
        }
        if let Some(a) = &self.arxiv {
            out.push(Link { label: format!("arXiv {a}"), href: format!("https://arxiv.org/abs/{a}") });
        }
        if let Some(u) = &self.url {
            out.push(Link { label: "link".into(), href: u.clone() });
        }
        out.push(Link {
            label: "DBLP".into(),
            href: format!("https://dblp.org/search?q={}", percent_encode(&self.title)),
        });
        out
    }
}

/// Percent-encodes everything except unreserved characters (RFC 3986).
pub fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn citation_and_links() {
        let r = Reference {
            key: "GGM86".into(),
            authors: vec!["Oded Goldreich".into(), "Shafi Goldwasser".into(), "Silvio Micali".into()],
            title: "How to Construct Random Functions".into(),
            venue: "JACM".into(),
            year: 1986,
            eprint: Some("1986/001".into()),
            arxiv: None,
            url: None,
        };
        assert_eq!(r.citation(), "Goldreich, Goldwasser, Micali. How to Construct Random Functions. JACM, 1986.");
        let at = Reference { venue: "FOCS 1986".into(), title: "Why?".into(), ..r.clone() };
        assert_eq!(at.citation(), "Goldreich, Goldwasser, Micali. Why? FOCS 1986.");
        let links = r.links();
        assert_eq!(links[0].href, "https://eprint.iacr.org/1986/001");
        assert!(links[1].href.ends_with("How%20to%20Construct%20Random%20Functions"));
    }
}
