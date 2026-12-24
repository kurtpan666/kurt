//! Turns whatever a paper site serves into paper records: RSS 2.0 and 1.0,
//! Atom (including the arXiv API), JSON Feed, generic JSON APIs, and HTML
//! pages (feed discovery, `citation_*` metadata, and links to ePrint, arXiv
//! or PDFs).

use serde::Serialize;
use serde_json::Value;

use crate::normalize::{self, plain_text, resolve_url, split_authors};
use crate::paper::{Paper, looks_placeholder};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    Rss,
    Atom,
    JsonFeed,
    Json,
    Html,
    Unknown,
}

/// What one document yielded.
#[derive(Clone, Debug, Serialize)]
pub struct Parsed {
    pub format: Format,
    pub papers: Vec<Paper>,
    /// The next page, when the document links to one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    /// Feeds an HTML page advertises with `<link rel="alternate">`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub alternates: Vec<String>,
}

pub fn detect(content_type: Option<&str>, body: &str) -> Format {
    let ct = content_type.unwrap_or("").to_ascii_lowercase();
    let head = body.trim_start_matches('\u{feff}').trim_start();
    if head.starts_with('{') || head.starts_with('[') {
        return if head.contains("jsonfeed.org/version") { Format::JsonFeed } else { Format::Json };
    }
    if ct.contains("json") {
        return Format::Json;
    }
    let lower: String = head.chars().take(2048).collect::<String>().to_ascii_lowercase();
    if lower.starts_with("<?xml")
        || lower.starts_with("<rss")
        || lower.starts_with("<feed")
        || lower.starts_with("<rdf")
    {
        if lower.contains("<feed") {
            return Format::Atom;
        }
        if lower.contains("<rss") || lower.contains("<rdf") || lower.contains("<channel") {
            return Format::Rss;
        }
        // An XML prolog followed by something else.
        if lower.contains("<html") {
            return Format::Html;
        }
        return Format::Unknown;
    }
    if lower.contains("<html") || lower.contains("<!doctype html") || lower.contains("<body") || ct.contains("html") {
        return Format::Html;
    }
    if ct.contains("xml") {
        if lower.contains("<feed") {
            return Format::Atom;
        }
        return Format::Rss;
    }
    Format::Unknown
}

/// Parses one document fetched from `url`. `source` labels the records.
pub fn parse_document(body: &str, content_type: Option<&str>, url: &str, source: &str) -> Parsed {
    let format = detect(content_type, body);
    let mut parsed = match format {
        Format::Rss | Format::Atom => parse_xml_feed(body, url, source).unwrap_or(Parsed {
            format,
            papers: Vec::new(),
            next: None,
            alternates: Vec::new(),
        }),
        Format::JsonFeed | Format::Json => parse_json(body, url, source),
        Format::Html => parse_html(body, url, source),
        Format::Unknown => Parsed { format, papers: Vec::new(), next: None, alternates: Vec::new() },
    };
    parsed.papers = parsed
        .papers
        .into_iter()
        .map(Paper::finish)
        .filter(|p| !p.title.is_empty() || p.eprint.is_some() || p.arxiv.is_some())
        .collect();
    parsed
}

// --------------------------------------------------------------------- XML

fn local<'a>(n: &roxmltree::Node<'a, '_>) -> &'a str {
    n.tag_name().name()
}

fn child<'a, 'i>(n: &roxmltree::Node<'a, 'i>, name: &str) -> Option<roxmltree::Node<'a, 'i>> {
    n.children().find(|c| c.is_element() && local(c) == name)
}

fn children<'a, 'i>(n: &roxmltree::Node<'a, 'i>, name: &'a str) -> impl Iterator<Item = roxmltree::Node<'a, 'i>> + 'a
where
    'i: 'a,
{
    n.children().filter(move |c| c.is_element() && local(c) == name)
}

/// The text content of an element, including CDATA and nested markup.
fn text_of(n: &roxmltree::Node) -> String {
    let mut s = String::new();
    for d in n.descendants() {
        if d.is_text()
            && let Some(t) = d.text()
        {
            s.push_str(t);
        }
    }
    s.trim().to_string()
}

fn child_text(n: &roxmltree::Node, name: &str) -> Option<String> {
    child(n, name).map(|c| text_of(&c)).filter(|s| !s.is_empty())
}

fn parse_xml_feed(body: &str, url: &str, source: &str) -> Option<Parsed> {
    let text = normalize::xml_safe_entities(body.trim_start_matches('\u{feff}'));
    let opts = roxmltree::ParsingOptions { allow_dtd: true, nodes_limit: 5_000_000, ..Default::default() };
    let doc = roxmltree::Document::parse_with_options(&text, opts).ok()?;
    let root = doc.root_element();
    match local(&root) {
        "feed" => Some(parse_atom(&root, url, source)),
        "rss" | "RDF" => Some(parse_rss(&root, url, source)),
        _ => None,
    }
}

fn parse_rss(root: &roxmltree::Node, url: &str, source: &str) -> Parsed {
    let mut papers = Vec::new();
    let mut next = None;
    // RSS 2.0 nests items in <channel>; RSS 1.0 (RDF) makes them siblings.
    let items: Vec<roxmltree::Node> = root.descendants().filter(|n| n.is_element() && local(n) == "item").collect();
    for ch in root.descendants().filter(|n| n.is_element() && local(n) == "link") {
        if ch.attribute("rel") == Some("next")
            && let Some(h) = ch.attribute("href")
        {
            next = Some(resolve_url(url, h));
        }
    }
    for it in items {
        let mut p = Paper { sources: vec![source.to_string()], ..Paper::default() };
        p.title = child_text(&it, "title").unwrap_or_default();
        let link = child_text(&it, "link")
            .or_else(|| it.attribute(("http://www.w3.org/1999/02/22-rdf-syntax-ns#", "about")).map(String::from));
        let guid = child(&it, "guid").map(|g| (text_of(&g), g.attribute("isPermaLink") != Some("false")));
        p.url = link
            .or_else(|| guid.as_ref().filter(|(g, perma)| *perma && g.starts_with("http")).map(|(g, _)| g.clone()))
            .map(|l| resolve_url(url, &l));
        // Prefer the plain description; `content:encoded` is often the
        // whole post.
        p.summary = child_text(&it, "description")
            .or_else(|| child_text(&it, "summary"))
            .or_else(|| child_text(&it, "encoded"))
            .unwrap_or_default();
        let mut authors = Vec::new();
        for name in ["creator", "author", "authors"] {
            for a in children(&it, name) {
                authors.extend(split_authors(&text_of(&a)));
            }
        }
        p.authors = authors;
        p.date = ["pubDate", "date", "published", "updated", "issued"]
            .iter()
            .find_map(|n| child_text(&it, n))
            .and_then(|d| normalize::parse_date(&d));
        p.tags = children(&it, "category")
            .chain(children(&it, "subject"))
            .map(|c| text_of(&c))
            .filter(|t| !t.is_empty())
            .collect();
        for enc in children(&it, "enclosure") {
            if let Some(u) = enc.attribute("url")
                && (enc.attribute("type").is_some_and(|t| t.contains("pdf"))
                    || u.to_ascii_lowercase().ends_with(".pdf"))
            {
                p.pdf_url = Some(resolve_url(url, u));
            }
        }
        if let Some((g, _)) = &guid {
            p.eprint = normalize::eprint_from_url(g);
            p.arxiv = normalize::arxiv_from_url(g);
        }
        p.doi =
            child_text(&it, "doi").or_else(|| child_text(&it, "identifier")).and_then(|d| normalize::doi_from_text(&d));
        papers.push(p);
    }
    Parsed { format: Format::Rss, papers, next, alternates: Vec::new() }
}

fn parse_atom(root: &roxmltree::Node, url: &str, source: &str) -> Parsed {
    let mut papers = Vec::new();
    let next = children(root, "link")
        .find(|l| l.attribute("rel") == Some("next"))
        .and_then(|l| l.attribute("href"))
        .map(|h| resolve_url(url, h));
    for e in children(root, "entry") {
        let mut p = Paper { sources: vec![source.to_string()], ..Paper::default() };
        p.title = child_text(&e, "title").unwrap_or_default();
        for l in children(&e, "link") {
            let Some(href) = l.attribute("href") else { continue };
            let href = resolve_url(url, href);
            let rel = l.attribute("rel").unwrap_or("alternate");
            let is_pdf = l.attribute("type").is_some_and(|t| t.contains("pdf")) || l.attribute("title") == Some("pdf");
            if is_pdf {
                p.pdf_url = Some(href);
            } else if rel == "alternate" && p.url.is_none() {
                p.url = Some(href);
            }
        }
        let id = child_text(&e, "id").unwrap_or_default();
        if p.url.is_none() && id.starts_with("http") {
            p.url = Some(id.clone());
        }
        p.eprint = normalize::eprint_from_url(&id);
        p.arxiv = normalize::arxiv_from_url(&id);
        p.summary = child_text(&e, "summary").or_else(|| child_text(&e, "content")).unwrap_or_default();
        p.authors = children(&e, "author")
            .filter_map(|a| child_text(&a, "name").or_else(|| Some(text_of(&a)).filter(|s| !s.is_empty())))
            .collect();
        p.date = ["published", "updated", "issued", "date"]
            .iter()
            .find_map(|n| child_text(&e, n))
            .and_then(|d| normalize::parse_date(&d));
        p.tags = children(&e, "category")
            .filter_map(|c| {
                c.attribute("term").map(String::from).or_else(|| Some(text_of(&c)).filter(|s| !s.is_empty()))
            })
            .collect();
        p.doi = child_text(&e, "doi");
        p.venue = child_text(&e, "journal_ref");
        papers.push(p);
    }
    Parsed { format: Format::Atom, papers, next, alternates: Vec::new() }
}

// -------------------------------------------------------------------- JSON

const LIST_KEYS: [&str; 12] = [
    "papers",
    "items",
    "entries",
    "data",
    "results",
    "posts",
    "articles",
    "records",
    "hits",
    "stories",
    "documents",
    "list",
];

/// Finds the array of paper-like objects in a JSON document.
fn find_items(v: &Value, depth: usize) -> Option<&Vec<Value>> {
    match v {
        Value::Array(a) if a.iter().any(is_paperish) => Some(a),
        Value::Object(o) if depth < 4 => {
            for k in LIST_KEYS {
                if let Some(found) = o.get(k).and_then(|x| find_items(x, depth + 1)) {
                    return Some(found);
                }
            }
            o.values().find_map(|x| find_items(x, depth + 1))
        }
        _ => None,
    }
}

fn is_paperish(v: &Value) -> bool {
    match v {
        Value::Object(o) => {
            let o = o.get("paper").and_then(Value::as_object).unwrap_or(o);
            ["title", "name", "paper_title", "headline"].iter().any(|k| o.get(*k).is_some_and(Value::is_string))
        }
        _ => false,
    }
}

fn get_str(o: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|k| match o.get(*k) {
        Some(Value::String(s)) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Some(Value::Number(n)) => Some(n.to_string()),
        _ => None,
    })
}

/// A list of names from strings, arrays of strings or arrays of objects.
fn get_names(o: &serde_json::Map<String, Value>, keys: &[&str]) -> Vec<String> {
    for k in keys {
        match o.get(*k) {
            Some(Value::String(s)) => return split_authors(s),
            Some(Value::Array(a)) => {
                let mut out = Vec::new();
                for x in a {
                    match x {
                        Value::String(s) => out.push(s.trim().to_string()),
                        Value::Object(m) => {
                            if let Some(n) =
                                get_str(m, &["name", "full_name", "fullName", "display_name", "label", "title"])
                            {
                                out.push(n);
                            } else if let (Some(f), Some(l)) = (
                                get_str(m, &["first_name", "firstName", "given"]),
                                get_str(m, &["last_name", "lastName", "family"]),
                            ) {
                                out.push(format!("{f} {l}"));
                            }
                        }
                        _ => {}
                    }
                }
                if !out.is_empty() {
                    return out;
                }
            }
            Some(Value::Object(m)) => {
                if let Some(n) = get_str(m, &["name", "full_name", "fullName"]) {
                    return vec![n];
                }
            }
            _ => {}
        }
    }
    Vec::new()
}

fn next_link(v: &Value, url: &str) -> Option<String> {
    let o = v.as_object()?;
    let direct = get_str(o, &["next", "next_page", "nextPage", "next_url", "nextUrl"]);
    let nested = o.get("links").and_then(Value::as_object).and_then(|l| get_str(l, &["next"]));
    let nested2 = o.get("pagination").and_then(Value::as_object).and_then(|l| get_str(l, &["next", "next_url"]));
    direct
        .or(nested)
        .or(nested2)
        .filter(|s| s.starts_with("http") || s.starts_with('/') || s.starts_with('?'))
        .map(|s| resolve_url(url, &s))
}

fn parse_json(body: &str, url: &str, source: &str) -> Parsed {
    let Ok(v) = serde_json::from_str::<Value>(body.trim_start_matches('\u{feff}')) else {
        return Parsed { format: Format::Json, papers: Vec::new(), next: None, alternates: Vec::new() };
    };
    let format = if v.get("version").and_then(Value::as_str).is_some_and(|s| s.contains("jsonfeed.org")) {
        Format::JsonFeed
    } else {
        Format::Json
    };
    let next = next_link(&v, url).or_else(|| get_str(v.as_object().unwrap_or(&serde_json::Map::new()), &["next_url"]));
    let mut papers = Vec::new();
    if let Some(items) = find_items(&v, 0) {
        for it in items {
            let Some(o) = it.as_object() else { continue };
            let o = o.get("paper").and_then(Value::as_object).unwrap_or(o);
            papers.push(json_paper(o, url, source));
        }
    }
    Parsed { format, papers, next, alternates: Vec::new() }
}

fn json_paper(o: &serde_json::Map<String, Value>, url: &str, source: &str) -> Paper {
    let mut p = Paper { sources: vec![source.to_string()], ..Paper::default() };
    p.title = get_str(o, &["title", "name", "paper_title", "headline"]).unwrap_or_default();
    p.authors = get_names(o, &["authors", "author", "creators", "creator", "by", "people"]);
    p.summary = get_str(
        o,
        &["abstract", "summary", "content_text", "description", "tldr", "excerpt", "content_html", "content", "text"],
    )
    .unwrap_or_default();
    p.url =
        get_str(o, &["url", "link", "html_url", "permalink", "external_url", "href", "page", "paper_url", "abs_url"])
            .map(|u| resolve_url(url, &u));
    p.pdf_url = get_str(o, &["pdf", "pdf_url", "pdfUrl", "pdf_link", "pdfLink"]).map(|u| resolve_url(url, &u));
    if p.pdf_url.is_none()
        && let Some(Value::Array(att)) = o.get("attachments")
    {
        p.pdf_url = att
            .iter()
            .filter_map(Value::as_object)
            .find(|a| get_str(a, &["mime_type", "type"]).is_some_and(|t| t.contains("pdf")))
            .and_then(|a| get_str(a, &["url"]))
            .map(|u| resolve_url(url, &u));
    }
    p.eprint =
        get_str(o, &["eprint", "eprint_id", "eprintId", "iacr", "iacr_id"]).and_then(|s| normalize::parse_eprint(&s));
    p.arxiv = get_str(o, &["arxiv", "arxiv_id", "arxivId"]).and_then(|s| normalize::parse_arxiv(&s));
    p.doi = get_str(o, &["doi", "DOI"]).and_then(|s| normalize::doi_from_text(&s));
    p.date = get_str(
        o,
        &[
            "date",
            "date_published",
            "published",
            "published_at",
            "publishedAt",
            "pubDate",
            "created_at",
            "createdAt",
            "time",
            "timestamp",
            "updated_at",
            "year",
        ],
    )
    .and_then(|d| normalize::parse_date(&d));
    p.venue = get_str(o, &["venue", "conference", "journal", "booktitle", "publication"])
        .as_deref()
        .and_then(crate::browse::venue_named);
    p.tags = get_names(o, &["tags", "categories", "keywords", "topics", "labels", "category"]);
    // An id like "2024/123" or "arXiv:2401.00001" is as good as a link.
    if let Some(id) = get_str(o, &["id", "paper_id", "uid", "slug"]) {
        if p.eprint.is_none() {
            p.eprint = normalize::parse_eprint(&id);
        }
        if p.arxiv.is_none() && p.eprint.is_none() {
            p.arxiv = normalize::arxiv_from_text(&id).or_else(|| normalize::parse_arxiv(&id));
        }
        if p.url.is_none() && id.starts_with("http") {
            p.url = Some(id);
        }
    }
    p
}

// -------------------------------------------------------------------- HTML

/// A minimal HTML tokenizer: start tags with attributes, end tags and
/// text, skipping comments, scripts and styles.
#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Start(String, Vec<(String, String)>),
    End(String),
    Text(String),
}

fn tokenize(html: &str) -> Vec<Tok> {
    let b = html.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let mut text_start = 0;
    while i < b.len() {
        if b[i] != b'<' {
            i += 1;
            continue;
        }
        if text_start < i {
            out.push(Tok::Text(html[text_start..i].to_string()));
        }
        if html[i..].starts_with("<!--") {
            i = html[i..].find("-->").map(|e| i + e + 3).unwrap_or(b.len());
            text_start = i;
            continue;
        }
        let Some(close) = html[i..].find('>').map(|e| i + e) else {
            text_start = i;
            break;
        };
        let inner = &html[i + 1..close];
        i = close + 1;
        text_start = i;
        if inner.starts_with('!') || inner.starts_with('?') {
            continue;
        }
        if let Some(name) = inner.strip_prefix('/') {
            out.push(Tok::End(name.trim().to_ascii_lowercase()));
            continue;
        }
        let name_end = inner.find(|c: char| c.is_whitespace() || c == '/').unwrap_or(inner.len());
        let name = inner[..name_end].to_ascii_lowercase();
        if name.is_empty() {
            continue;
        }
        let attrs = parse_attrs(&inner[name_end..]);
        let raw = name == "script" || name == "style";
        out.push(Tok::Start(name.clone(), attrs));
        if raw {
            let end_tag = format!("</{name}");
            let lower = html[i..].to_ascii_lowercase();
            i = lower.find(&end_tag).map(|e| i + e).unwrap_or(b.len());
            text_start = i;
        }
    }
    if text_start < b.len() {
        out.push(Tok::Text(html[text_start..].to_string()));
    }
    out
}

fn parse_attrs(s: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/') {
            i += 1;
        }
        let start = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'=' && b[i] != b'/' {
            i += 1;
        }
        if start == i {
            break;
        }
        let name = s[start..i].to_ascii_lowercase();
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if i < b.len() && b[i] == b'=' {
            i += 1;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
                let q = b[i];
                let vs = i + 1;
                i = vs;
                while i < b.len() && b[i] != q {
                    i += 1;
                }
                value = s[vs..i.min(b.len())].to_string();
                i += 1;
            } else {
                let vs = i;
                while i < b.len() && !b[i].is_ascii_whitespace() {
                    i += 1;
                }
                value = s[vs..i].to_string();
            }
        }
        out.push((name, normalize::decode_entities(&value)));
    }
    out
}

fn attr<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
}

const BLOCKS: [&str; 7] = ["article", "li", "tr", "section", "dd", "dt", "p"];
const GENERIC_LINK_TEXT: [&str; 14] = [
    "pdf", "[pdf]", "link", "paper", "abstract", "eprint", "arxiv", "here", "html", "bibtex", "comments", "discuss",
    "source", "doi",
];

#[derive(Default)]
struct Block {
    depth: usize,
    tag: String,
    text: String,
    heading: String,
    strong: String,
    links: Vec<(String, String)>,
    authors: String,
    summary: String,
}

/// What class names say about an element's role.
fn role_of(classes: &str) -> Option<&'static str> {
    let c = classes.to_ascii_lowercase();
    if c.contains("author") || c.contains("byline") {
        Some("authors")
    } else if c.contains("abstract") || c.contains("summary") || c.contains("description") || c.contains("excerpt") {
        Some("summary")
    } else if c.contains("title") || c.contains("headline") {
        Some("title")
    } else {
        None
    }
}

fn parse_html(body: &str, url: &str, source: &str) -> Parsed {
    let toks = tokenize(body);
    let mut alternates = Vec::new();
    let mut next = None;
    let mut meta: Vec<(String, String)> = Vec::new();
    for t in &toks {
        if let Tok::Start(name, attrs) = t {
            match name.as_str() {
                "link" => {
                    let rel = attr(attrs, "rel").unwrap_or("").to_ascii_lowercase();
                    let ty = attr(attrs, "type").unwrap_or("").to_ascii_lowercase();
                    if let Some(h) = attr(attrs, "href") {
                        if rel.contains("alternate")
                            && (ty.contains("rss") || ty.contains("atom") || ty.contains("json"))
                        {
                            alternates.push(resolve_url(url, h));
                        } else if rel == "next" {
                            next = Some(resolve_url(url, h));
                        }
                    }
                }
                "meta" => {
                    if let (Some(n), Some(c)) =
                        (attr(attrs, "name").or_else(|| attr(attrs, "property")), attr(attrs, "content"))
                    {
                        meta.push((n.to_ascii_lowercase(), c.to_string()));
                    }
                }
                "a" if next.is_none()
                    && attr(attrs, "rel").is_some_and(|r| r.split_whitespace().any(|x| x == "next")) =>
                {
                    next = attr(attrs, "href").map(|h| resolve_url(url, h));
                }
                _ => {}
            }
        }
    }

    // A single paper's landing page (arXiv, ePrint and most publishers emit
    // Highwire `citation_*` tags).
    let mut papers = Vec::new();
    if let Some(p) = citation_meta(&meta, url, source) {
        papers.push(p);
        return Parsed { format: Format::Html, papers, next, alternates };
    }

    // A listing: group text and links into blocks, keep blocks that link to
    // a paper.
    let mut stack: Vec<Block> = Vec::new();
    let mut done: Vec<Block> = Vec::new();
    let mut depth = 0usize;
    let mut cur_link: Option<(String, String)> = None;
    let mut role_stack: Vec<(usize, &'static str)> = Vec::new();
    let mut in_heading = 0usize;
    let mut in_strong = 0usize;
    for t in &toks {
        match t {
            Tok::Start(name, attrs) => {
                let void = matches!(name.as_str(), "br" | "img" | "hr" | "meta" | "link" | "input" | "wbr" | "source");
                if void {
                    if name == "br"
                        && let Some(b) = stack.last_mut()
                    {
                        b.text.push(' ');
                    }
                    continue;
                }
                depth += 1;
                let classes = attr(attrs, "class").unwrap_or("").to_string();
                let is_block = BLOCKS.contains(&name.as_str())
                    || (name == "div" && {
                        let c = classes.to_ascii_lowercase();
                        ["item", "entry", "paper", "post", "story", "card", "result", "row"]
                            .iter()
                            .any(|k| c.contains(k))
                    });
                if is_block {
                    stack.push(Block { depth, tag: name.clone(), ..Block::default() });
                }
                if let Some(r) = role_of(&classes) {
                    role_stack.push((depth, r));
                }
                if matches!(name.as_str(), "h1" | "h2" | "h3" | "h4" | "h5" | "h6") {
                    in_heading += 1;
                }
                if matches!(name.as_str(), "strong" | "b") {
                    in_strong += 1;
                }
                if name == "a"
                    && let Some(h) = attr(attrs, "href")
                {
                    cur_link = Some((resolve_url(url, h), String::new()));
                }
            }
            Tok::End(name) => {
                if name == "a"
                    && let Some((href, text)) = cur_link.take()
                    && let Some(b) = stack.last_mut()
                {
                    b.links.push((href, plain_text(&text)));
                }
                if matches!(name.as_str(), "h1" | "h2" | "h3" | "h4" | "h5" | "h6") {
                    in_heading = in_heading.saturating_sub(1);
                }
                if matches!(name.as_str(), "strong" | "b") {
                    in_strong = in_strong.saturating_sub(1);
                }
                while role_stack.last().is_some_and(|(d, _)| *d >= depth) {
                    role_stack.pop();
                }
                if stack.last().is_some_and(|b| b.depth >= depth && &b.tag == name)
                    && let Some(b) = stack.pop()
                {
                    // Links in a nested block also belong to the parent.
                    if let Some(parent) = stack.last_mut() {
                        parent.text.push(' ');
                        parent.text.push_str(&b.text);
                        parent.links.extend(b.links.iter().cloned());
                        if parent.heading.is_empty() {
                            parent.heading = b.heading.clone();
                        }
                        if parent.authors.is_empty() {
                            parent.authors = b.authors.clone();
                        }
                        if parent.summary.is_empty() {
                            parent.summary = b.summary.clone();
                        }
                    }
                    done.push(b);
                }
                depth = depth.saturating_sub(1);
            }
            Tok::Text(s) => {
                if let Some((_, text)) = cur_link.as_mut() {
                    text.push_str(s);
                }
                if let Some(b) = stack.last_mut() {
                    b.text.push_str(s);
                    if in_heading > 0 {
                        b.heading.push_str(s);
                    } else if in_strong > 0 && b.strong.len() < 400 {
                        b.strong.push_str(s);
                    }
                    match role_stack.last().map(|(_, r)| *r) {
                        Some("authors") => b.authors.push_str(s),
                        Some("summary") => b.summary.push_str(s),
                        Some("title") => b.heading.push_str(s),
                        _ => {}
                    }
                }
            }
        }
    }
    done.append(&mut stack);

    // A block describes a paper when it links to exactly one paper; blocks
    // linking to several are containers. For each paper, the largest such
    // block is the whole entry (title, authors and abstract included).
    let mut best: std::collections::BTreeMap<String, &Block> = std::collections::BTreeMap::new();
    for b in &done {
        let keys: std::collections::BTreeSet<String> =
            b.links.iter().filter(|(h, _)| paper_link(h).is_some()).map(|(h, _)| paper_key(h)).collect();
        if keys.len() != 1 {
            continue;
        }
        let Some(key) = keys.into_iter().next() else { continue };
        let entry = best.entry(key).or_insert(b);
        if b.text.len() > entry.text.len() {
            *entry = b;
        }
    }
    for b in best.values() {
        let Some((href, kind)) = b.links.iter().find_map(|(h, _)| paper_link(h).map(|k| (h.clone(), k))) else {
            continue;
        };
        let link_title = b
            .links
            .iter()
            .filter(|(h, t)| {
                let tl = t.to_ascii_lowercase();
                !t.is_empty()
                    && !GENERIC_LINK_TEXT.contains(&tl.as_str())
                    && !looks_placeholder(t)
                    && (paper_link(h).is_some() || t.len() > 24)
            })
            .max_by_key(|(_, t)| t.len())
            .map(|(_, t)| t.clone());
        let heading = plain_text(&b.heading);
        let strong = plain_text(&b.strong);
        // A heading that merely wraps the paper link plus decoration
        // ("Title (arxiv.org)") yields to the link text.
        let (first, second) = match link_title {
            Some(l) if heading.contains(l.as_str()) => (Some(l), Some(heading)),
            l => (Some(heading), l),
        };
        let title = [first, second, Some(strong)]
            .into_iter()
            .flatten()
            .find(|t| t.len() >= 8 && !looks_placeholder(t))
            .unwrap_or_default();
        let mut p = Paper { sources: vec![source.to_string()], title, ..Paper::default() };
        match kind {
            LinkKind::Pdf => p.pdf_url = Some(href.clone()),
            _ => p.url = Some(href.clone()),
        }
        for (h, _) in &b.links {
            if p.eprint.is_none() {
                p.eprint = normalize::eprint_from_url(h);
            }
            if p.arxiv.is_none() {
                p.arxiv = normalize::arxiv_from_url(h);
            }
            if p.pdf_url.is_none() && h.to_ascii_lowercase().ends_with(".pdf") {
                p.pdf_url = Some(h.clone());
            }
        }
        p.authors = split_authors(&b.authors);
        p.summary = plain_text(&b.summary);
        let text = plain_text(&b.text);
        p.date = normalize::parse_date(&text).filter(|d| d.len() == 10);
        if p.title.is_empty() {
            p.title = match (&p.eprint, &p.arxiv) {
                (Some(e), _) => format!("ePrint {e}"),
                (None, Some(a)) => format!("arXiv {a}"),
                _ => continue,
            };
        }
        papers.push(p);
    }
    // Keep the page's order rather than block size order.
    let order = |p: &Paper| -> usize {
        let needle = p.url.as_deref().or(p.pdf_url.as_deref()).unwrap_or("");
        let rel = needle.rsplit('/').next().unwrap_or(needle);
        body.find(rel).unwrap_or(usize::MAX)
    };
    papers.sort_by_key(order);
    Parsed { format: Format::Html, papers, next, alternates }
}

/// Links to the same paper (landing page, PDF, versions) share a key.
fn paper_key(href: &str) -> String {
    if let Some(e) = normalize::eprint_from_url(href) {
        return format!("eprint:{e}");
    }
    if let Some(a) = normalize::arxiv_from_url(href) {
        return format!("arxiv:{a}");
    }
    href.split(['?', '#']).next().unwrap_or(href).trim_end_matches(".pdf").trim_end_matches('/').to_string()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LinkKind {
    Eprint,
    Arxiv,
    Doi,
    Pdf,
}

fn paper_link(href: &str) -> Option<LinkKind> {
    if normalize::eprint_from_url(href).is_some() {
        Some(LinkKind::Eprint)
    } else if normalize::arxiv_from_url(href).is_some() {
        Some(LinkKind::Arxiv)
    } else if href.contains("doi.org/10.") {
        Some(LinkKind::Doi)
    } else if href.to_ascii_lowercase().split(['?', '#']).next().is_some_and(|p| p.ends_with(".pdf")) {
        Some(LinkKind::Pdf)
    } else {
        None
    }
}

fn citation_meta(meta: &[(String, String)], url: &str, source: &str) -> Option<Paper> {
    let get = |k: &str| meta.iter().find(|(n, _)| n == k).map(|(_, v)| v.trim().to_string()).filter(|v| !v.is_empty());
    let title = get("citation_title")?;
    let mut p = Paper { sources: vec![source.to_string()], title, ..Paper::default() };
    p.authors = meta.iter().filter(|(n, _)| n == "citation_author").map(|(_, v)| author_name(v)).collect();
    p.summary =
        get("citation_abstract").or_else(|| get("description")).or_else(|| get("og:description")).unwrap_or_default();
    p.pdf_url = get("citation_pdf_url").map(|u| resolve_url(url, &u));
    p.url = get("citation_abstract_html_url")
        .or_else(|| get("og:url"))
        .map(|u| resolve_url(url, &u))
        .or_else(|| Some(url.to_string()));
    p.date = get("citation_publication_date")
        .or_else(|| get("citation_date"))
        .or_else(|| get("citation_online_date"))
        .and_then(|d| normalize::parse_date(&d));
    p.doi = get("citation_doi").and_then(|d| normalize::doi_from_text(&d));
    p.arxiv = get("citation_arxiv_id").and_then(|a| normalize::parse_arxiv(&a));
    p.venue = get("citation_conference_title").or_else(|| get("citation_journal_title"));
    p.tags = meta
        .iter()
        .filter(|(n, _)| n == "citation_keywords")
        .flat_map(|(_, v)| v.split([',', ';']).map(|s| s.trim().to_string()))
        .collect();
    Some(p)
}

/// Highwire author tags are often "Last, First".
fn author_name(s: &str) -> String {
    match s.split_once(',') {
        Some((last, first)) if !first.trim().is_empty() && !last.contains(' ') => {
            format!("{} {}", first.trim(), last.trim())
        }
        _ => s.trim().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_formats() {
        assert_eq!(detect(None, "<?xml version=\"1.0\"?><rss version=\"2.0\">"), Format::Rss);
        assert_eq!(detect(None, "<feed xmlns=\"http://www.w3.org/2005/Atom\">"), Format::Atom);
        assert_eq!(detect(None, "{\"version\":\"https://jsonfeed.org/version/1.1\",\"items\":[]}"), Format::JsonFeed);
        assert_eq!(detect(Some("application/json"), "[{\"title\":\"x\"}]"), Format::Json);
        assert_eq!(detect(None, "<!DOCTYPE html><html><body></body></html>"), Format::Html);
        assert_eq!(detect(None, "plain text"), Format::Unknown);
    }

    #[test]
    fn tokenizer_skips_scripts_and_comments() {
        let toks = tokenize(
            "<p class=\"x\">a<!-- <a href=no> --><script>var s = '<a href=no>';</script><a href='y'>b</a></p>",
        );
        let hrefs: Vec<&str> = toks
            .iter()
            .filter_map(|t| match t {
                Tok::Start(n, a) if n == "a" => attr(a, "href"),
                _ => None,
            })
            .collect();
        assert_eq!(hrefs, vec!["y"]);
    }

    #[test]
    fn author_names() {
        assert_eq!(author_name("Groth, Jens"), "Jens Groth");
        assert_eq!(author_name("Jens Groth"), "Jens Groth");
    }
}
