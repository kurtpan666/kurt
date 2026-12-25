//! Normalization of what feeds and pages say about a paper: identifiers
//! (IACR ePrint, arXiv, DOI), dates, author lists and text.

use std::sync::LazyLock;

use chrono::{DateTime, NaiveDate};
use regex::Regex;

static EPRINT_URL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)eprint\.iacr\.org/(?:archive/)?(\d{4})/(\d{1,5})\b").expect("valid regex"));
static EPRINT_TEXT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:e-?print|iacr|cryptology e-?print archive(?:,)?(?: paper| report)?)\s*[:#]?\s*(?:paper\s+|report\s+)?(\d{4})/(\d{1,5})\b")
        .expect("valid regex")
});
static ARXIV_URL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)arxiv\.org/(?:abs|pdf|html|format)/((?:\d{4}\.\d{4,5})|(?:[a-z][a-z\-]*(?:\.[a-z]{2})?/\d{7}))(?:v\d+)?",
    )
    .expect("valid regex")
});
static ARXIV_TEXT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\barxiv\s*[:]?\s*((?:\d{4}\.\d{4,5})|(?:[a-z][a-z\-]*(?:\.[a-z]{2})?/\d{7}))(?:v\d+)?\b")
        .expect("valid regex")
});
static DOI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"\b(10\.\d{4,9}/[^\s"'<>]+)"#).expect("valid regex"));
static ISO_DATE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b((?:19|20)\d{2})-(\d{2})-(\d{2})").expect("valid regex"));
static YEAR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b((?:19|20)\d{2})\b").expect("valid regex"));
/// Attributes of a tag; they need values, see [`TAG`].
const ATTRS: &str = r#"(?:\s+[\w:.-]+\s*=\s*(?:"[^"]*"|'[^']*'|[^\s"'<>=]+))*\s*/?>"#;
/// The elements feeds, landing pages and publishers (HTML, JATS, MathML) put
/// into titles and abstracts.
const ELEMENTS: &str = "a|abbr|abstract|article|aside|b|bdi|big|blockquote|body|bold|br|center|cite|code|dd|del|dfn|\
    disp-formula|div|dl|dt|em|ext-link|figcaption|figure|font|footer|h[1-6]|head|header|hr|html|i|img|inline-formula|\
    ins|italic|kbd|label|li|list|list-item|main|mark|math|mfrac|mi|mn|mo|monospace|mover|mrow|mspace|msqrt|mstyle|\
    msub|msubsup|msup|mtable|mtd|mtext|mtr|munder|munderover|nav|ol|p|pre|q|s|samp|sc|script|sec|section|small|span|\
    strike|strong|style|sub|sup|svg|table|tbody|td|tex-math|th|thead|time|title|tr|tt|u|ul|var|wbr|xref";
/// Markup. Only known elements count, and only with well-formed attributes:
/// in `for $a < b$ and $c > d$` the angle brackets are mathematics.
static TAG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(r"(?is)<!--.*?-->|<!\[CDATA\[|\]\]>|</?(?:jats:|mml:|m:)?(?:{ELEMENTS}){ATTRS}"))
        .expect("valid regex")
});
/// Elements that end a paragraph.
static PARAGRAPH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"(?i)</?(?:jats:)?(?:p|div|li|ul|ol|sec|section|h[1-6]|blockquote){ATTRS}|<br\s*/?>\s*<br\s*/?>"
    ))
    .expect("valid regex")
});
static BLANK_LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\n[ \t\r]*\n\s*").expect("valid regex"));
static SPACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").expect("valid regex"));

/// An IACR ePrint identifier, `YYYY/NNN` with at least three digits.
pub fn eprint_id(year: &str, num: &str) -> String {
    let n: u32 = num.parse().unwrap_or(0);
    format!("{year}/{n:03}")
}

/// Finds an ePrint identifier in a URL.
pub fn eprint_from_url(s: &str) -> Option<String> {
    EPRINT_URL.captures(s).map(|c| eprint_id(&c[1], &c[2]))
}

/// Finds an ePrint identifier in a URL or free text ("ePrint 2024/123",
/// "Cryptology ePrint Archive, Paper 2024/123").
pub fn eprint_from_text(s: &str) -> Option<String> {
    eprint_from_url(s).or_else(|| EPRINT_TEXT.captures(s).map(|c| eprint_id(&c[1], &c[2])))
}

/// Accepts an identifier as written in data ("2024/123", "2024/50",
/// "eprint:2024/123", a URL).
pub fn parse_eprint(s: &str) -> Option<String> {
    let s = s.trim();
    if let Some(id) = eprint_from_text(s) {
        return Some(id);
    }
    let s = s.trim_start_matches("eprint:").trim_start_matches("ePrint:");
    let (y, n) = s.split_once('/')?;
    (y.len() == 4
        && y.chars().all(|c| c.is_ascii_digit())
        && !n.is_empty()
        && n.len() <= 5
        && n.chars().all(|c| c.is_ascii_digit()))
    .then(|| eprint_id(y, n))
}

/// Finds an arXiv identifier (without version) in a URL.
pub fn arxiv_from_url(s: &str) -> Option<String> {
    ARXIV_URL.captures(s).map(|c| c[1].to_string())
}

/// Finds an arXiv identifier in a URL or free text ("arXiv:2401.01234v2").
pub fn arxiv_from_text(s: &str) -> Option<String> {
    arxiv_from_url(s).or_else(|| ARXIV_TEXT.captures(s).map(|c| c[1].to_string()))
}

pub fn parse_arxiv(s: &str) -> Option<String> {
    let s = s.trim();
    if let Some(id) = arxiv_from_text(s) {
        return Some(id);
    }
    let bare = s.split('v').next().unwrap_or(s);
    let new_style = bare.len() >= 9
        && bare.as_bytes().get(4) == Some(&b'.')
        && bare[..4].chars().all(|c| c.is_ascii_digit())
        && bare[5..].chars().all(|c| c.is_ascii_digit());
    new_style.then(|| bare.to_string())
}

pub fn doi_from_text(s: &str) -> Option<String> {
    DOI.captures(s).map(|c| c[1].trim_end_matches(['.', ',', ';', ')']).to_string())
}

pub fn eprint_pdf(id: &str) -> String {
    format!("https://eprint.iacr.org/{id}.pdf")
}

pub fn eprint_page(id: &str) -> String {
    format!("https://eprint.iacr.org/{id}")
}

pub fn arxiv_pdf(id: &str) -> String {
    format!("https://arxiv.org/pdf/{id}")
}

pub fn arxiv_page(id: &str) -> String {
    format!("https://arxiv.org/abs/{id}")
}

/// A date as `YYYY-MM-DD`, or `YYYY` when only the year is known. Accepts
/// RFC 3339, RFC 2822, ISO dates, Unix timestamps and bare years.
pub fn parse_date(s: &str) -> Option<String> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    if let Ok(d) = DateTime::parse_from_rfc3339(s) {
        return Some(d.date_naive().format("%Y-%m-%d").to_string());
    }
    if let Ok(d) = DateTime::parse_from_rfc2822(s) {
        return Some(d.date_naive().format("%Y-%m-%d").to_string());
    }
    // RFC 2822 with a zone name chrono does not know ("UT", "EST" are fine,
    // "UTC" is not).
    if let Some(stripped) = s.strip_suffix(" UTC").or_else(|| s.strip_suffix(" Z"))
        && let Ok(d) = DateTime::parse_from_rfc2822(&format!("{stripped} +0000"))
    {
        return Some(d.date_naive().format("%Y-%m-%d").to_string());
    }
    if let Some(c) = ISO_DATE.captures(s)
        && NaiveDate::parse_from_str(&format!("{}-{}-{}", &c[1], &c[2], &c[3]), "%Y-%m-%d").is_ok()
    {
        return Some(format!("{}-{}-{}", &c[1], &c[2], &c[3]));
    }
    if s.len() >= 9 && s.len() <= 13 && s.chars().all(|c| c.is_ascii_digit()) {
        let mut secs: i64 = s.parse().ok()?;
        if s.len() == 13 {
            secs /= 1000;
        }
        return DateTime::from_timestamp(secs, 0).map(|d| d.date_naive().format("%Y-%m-%d").to_string());
    }
    for fmt in ["%d %B %Y", "%B %d, %Y", "%d %b %Y", "%b %d, %Y", "%Y/%m/%d", "%d/%m/%Y"] {
        if let Ok(d) = NaiveDate::parse_from_str(s, fmt) {
            return Some(d.format("%Y-%m-%d").to_string());
        }
    }
    YEAR.captures(s).map(|c| c[1].to_string())
}

/// The year of a normalized date.
pub fn year_of(date: &str) -> Option<u16> {
    date.get(..4)?.parse().ok()
}

/// Decodes the HTML entities that occur in feeds.
pub fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(end) = rest[1..].find(';').map(|e| e + 1).filter(|e| *e <= 12) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let name = &rest[1..end];
        let decoded = if let Some(hex) = name.strip_prefix("#x").or_else(|| name.strip_prefix("#X")) {
            u32::from_str_radix(hex, 16).ok().and_then(char::from_u32).map(String::from)
        } else if let Some(dec) = name.strip_prefix('#') {
            dec.parse::<u32>().ok().and_then(char::from_u32).map(String::from)
        } else {
            named_entity(name).map(String::from)
        };
        match decoded {
            Some(d) => {
                out.push_str(&d);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn named_entity(name: &str) -> Option<&'static str> {
    Some(match name {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "nbsp" => " ",
        "ndash" => "\u{2013}",
        "mdash" => "\u{2014}",
        "hellip" => "\u{2026}",
        "lsquo" => "\u{2018}",
        "rsquo" => "\u{2019}",
        "ldquo" => "\u{201C}",
        "rdquo" => "\u{201D}",
        "eacute" => "é",
        "egrave" => "è",
        "aacute" => "á",
        "agrave" => "à",
        "iacute" => "í",
        "oacute" => "ó",
        "uacute" => "ú",
        "auml" => "ä",
        "ouml" => "ö",
        "uuml" => "ü",
        "Auml" => "Ä",
        "Ouml" => "Ö",
        "Uuml" => "Ü",
        "szlig" => "ß",
        "ccedil" => "ç",
        "ntilde" => "ñ",
        "oslash" => "ø",
        "aring" => "å",
        "times" => "×",
        "middot" => "·",
        "copy" => "©",
        _ => return None,
    })
}

/// Named HTML entities are not defined in XML; feeds use them anyway.
/// Rewrites them as numeric references so that an XML parser accepts them.
pub fn xml_safe_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest[1..].find(';').map(|e| e + 1).filter(|e| *e <= 12);
        match end {
            Some(end) => {
                let name = &rest[1..end];
                let xml_known = matches!(name, "amp" | "lt" | "gt" | "quot" | "apos") || name.starts_with('#');
                if xml_known {
                    out.push_str(&rest[..=end]);
                } else if let Some(d) = named_entity(name) {
                    for c in d.chars() {
                        out.push_str(&format!("&#{};", c as u32));
                    }
                } else {
                    out.push_str("&amp;");
                    out.push_str(&rest[1..=end]);
                }
                rest = &rest[end + 1..];
            }
            None => {
                out.push_str("&amp;");
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Plain text from an HTML fragment: tags removed, entities decoded,
/// whitespace collapsed.
pub fn plain_text(s: &str) -> String {
    let no_tags = TAG.replace_all(s, " ");
    let decoded = decode_entities(&no_tags);
    // Entities may themselves encode markup (`&lt;p&gt;`).
    let decoded = if decoded.contains('<') && decoded.contains('>') {
        TAG.replace_all(&decoded, " ").into_owned()
    } else {
        decoded
    };
    SPACES.replace_all(decoded.trim(), " ").into_owned()
}

/// [`plain_text`] for an abstract: paragraphs (blank lines, `<p>`) stay
/// apart, separated by an empty line.
pub fn plain_paragraphs(s: &str) -> String {
    let marked = if s.contains("&lt;p") { decode_entities(s) } else { s.to_string() };
    let marked = PARAGRAPH.replace_all(&marked, "\n\n");
    BLANK_LINE.split(&marked).map(plain_text).filter(|p| !p.is_empty()).collect::<Vec<_>>().join("\n\n")
}

/// Splits an author field: "A, B and C", "A; B", "A & B", "A and B".
/// Email-style fields ("a@b.org (Name)") keep the name.
pub fn split_authors(s: &str) -> Vec<String> {
    let s = plain_text(s);
    let s = match (s.find('('), s.rfind(')')) {
        (Some(i), Some(j)) if s[..i].contains('@') && j > i => s[i + 1..j].to_string(),
        _ => s,
    };
    let sep: &[char] = if s.contains(';') { &[';'] } else { &[','] };
    let mut out = Vec::new();
    for part in s.split(sep) {
        for p in part.split(" and ").flat_map(|x| x.split(" & ")) {
            let p = p.trim().trim_start_matches("and ").trim();
            if !p.is_empty() && p.chars().any(char::is_alphabetic) && p.len() < 120 {
                out.push(p.to_string());
            }
        }
    }
    out
}

/// A title normalized for duplicate detection.
pub fn title_key(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .collect::<String>()
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Resolves a possibly relative link against the URL of the page it came
/// from.
pub fn resolve_url(base: &str, href: &str) -> String {
    let href = href.trim();
    if href.starts_with("http://") || href.starts_with("https://") {
        return href.to_string();
    }
    let scheme_end = base.find("://").map(|i| i + 3).unwrap_or(0);
    if let Some(rest) = href.strip_prefix("//") {
        let scheme = base.get(..scheme_end.saturating_sub(3)).unwrap_or("https");
        return format!("{scheme}://{rest}");
    }
    let host_end = base[scheme_end..].find('/').map(|i| i + scheme_end).unwrap_or(base.len());
    if href.starts_with('/') {
        return format!("{}{href}", &base[..host_end]);
    }
    if href.starts_with('?') {
        let path_end = base.find('?').unwrap_or(base.len());
        return format!("{}{href}", &base[..path_end]);
    }
    if href.starts_with('#') || href.is_empty() {
        return base.to_string();
    }
    let path = base.split(['?', '#']).next().unwrap_or(base);
    let dir_end = path.rfind('/').filter(|i| *i >= host_end).map(|i| i + 1);
    match dir_end {
        Some(i) => format!("{}{href}", &path[..i]),
        None => format!("{}/{href}", &base[..host_end]),
    }
}

/// The host part of a URL ("news.snark.express").
pub fn host_of(url: &str) -> String {
    let rest = url.split("://").nth(1).unwrap_or(url);
    rest.split(['/', '?', '#']).next().unwrap_or(rest).to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiers() {
        assert_eq!(eprint_from_url("https://eprint.iacr.org/2024/50.pdf").as_deref(), Some("2024/050"));
        assert_eq!(eprint_from_text("Cryptology ePrint Archive, Paper 2019/1047").as_deref(), Some("2019/1047"));
        assert_eq!(parse_eprint("2013/454").as_deref(), Some("2013/454"));
        assert_eq!(parse_eprint("not/an id"), None);
        assert_eq!(arxiv_from_url("http://arxiv.org/abs/2401.01234v3").as_deref(), Some("2401.01234"));
        assert_eq!(arxiv_from_text("see arXiv:cs/0101001v1").as_deref(), Some("cs/0101001"));
        assert_eq!(parse_arxiv("2310.12345v2").as_deref(), Some("2310.12345"));
        assert_eq!(doi_from_text("doi: 10.1145/3313276.3316380.").as_deref(), Some("10.1145/3313276.3316380"));
    }

    #[test]
    fn dates() {
        assert_eq!(parse_date("Mon, 01 Jul 2024 12:00:00 +0000").as_deref(), Some("2024-07-01"));
        assert_eq!(parse_date("Tue, 02 Jul 2024 08:00:00 GMT").as_deref(), Some("2024-07-02"));
        assert_eq!(parse_date("2024-03-05T10:00:00Z").as_deref(), Some("2024-03-05"));
        assert_eq!(parse_date("2023-11-30").as_deref(), Some("2023-11-30"));
        assert_eq!(parse_date("1700000000").as_deref(), Some("2023-11-14"));
        assert_eq!(parse_date("March 3, 2022").as_deref(), Some("2022-03-03"));
        assert_eq!(parse_date("2021").as_deref(), Some("2021"));
        assert_eq!(parse_date(""), None);
    }

    #[test]
    fn text_and_authors() {
        assert_eq!(plain_text("<p>Succinct &amp; <b>non</b>-interactive</p>"), "Succinct & non -interactive");
        assert_eq!(plain_text("&lt;p&gt;Escaped&lt;/p&gt;"), "Escaped");
        // Mathematics is not markup.
        assert_eq!(
            plain_text("for all $n < 2^{64}$ and $\\epsilon > 0$, $a<b$ and $c>d$"),
            "for all $n < 2^{64}$ and $\\epsilon > 0$, $a<b$ and $c>d$"
        );
        assert_eq!(plain_paragraphs("if $n<p$ and $q>r$"), "if $n<p$ and $q>r$");
        assert_eq!(plain_text(r#"<jats:p>We use <i class="x">it</i>.</jats:p><br/>"#), "We use it .");
        assert_eq!(plain_paragraphs("One\nline.\n\n  Two $a<b$.\n"), "One line.\n\nTwo $a<b$.");
        assert_eq!(plain_paragraphs("<p>One.</p><p>Two.</p>"), "One.\n\nTwo.");
        assert_eq!(
            split_authors("Alice Smith, Bob Jones and Carol King"),
            vec!["Alice Smith", "Bob Jones", "Carol King"]
        );
        assert_eq!(split_authors("x@y.org (Dana Scott)"), vec!["Dana Scott"]);
        assert_eq!(xml_safe_entities("a&nbsp;b &amp; c & d"), "a&#32;b &amp; c &amp; d");
        assert_eq!(title_key("SNARKs: Succinct!  Arguments"), "snarks succinct arguments");
    }

    #[test]
    fn urls() {
        assert_eq!(resolve_url("https://news.snark.express/", "/rss.xml"), "https://news.snark.express/rss.xml");
        assert_eq!(resolve_url("https://news.snark.express/a/b.html", "c.json"), "https://news.snark.express/a/c.json");
        assert_eq!(resolve_url("https://news.snark.express", "feed.xml"), "https://news.snark.express/feed.xml");
        assert_eq!(resolve_url("https://x.org/p?page=1", "?page=2"), "https://x.org/p?page=2");
        assert_eq!(resolve_url("https://x.org/", "//cdn.x.org/f"), "https://cdn.x.org/f");
        assert_eq!(host_of("https://News.Snark.Express/feed"), "news.snark.express");
    }
}
