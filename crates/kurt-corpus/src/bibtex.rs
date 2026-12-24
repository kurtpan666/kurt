//! BibTeX for corpus papers: the entry a paper came with, or one built from
//! what is known about it, under a readable citation key.

use std::sync::LazyLock;

use regex::Regex;

use crate::normalize;
use crate::paper::Paper;

static HEADER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(@\s*[A-Za-z]+\s*[{(]\s*)([^\s,{}()]+)(\s*,)").expect("valid regex"));
static KEY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[\w:.+-]+$").expect("valid regex"));

/// The citation key of the first entry in `bib`.
pub fn key_of(bib: &str) -> Option<&str> {
    HEADER.captures(bib).and_then(|c| c.get(2)).map(|m| m.as_str())
}

/// `bib` with the key of its first entry replaced.
pub fn with_key(bib: &str, key: &str) -> Option<String> {
    let m = HEADER.captures(bib)?.get(2)?;
    Some(format!("{}{key}{}", &bib[..m.start()], &bib[m.end()..]))
}

/// The value of a field of the first entry, without its delimiters.
pub fn field(bib: &str, name: &str) -> Option<String> {
    let re = Regex::new(&format!(r"(?i)[,\s]{}\s*=\s*", regex::escape(name))).ok()?;
    let rest = &bib[re.find(bib)?.end()..];
    let value = match rest.chars().next()? {
        '{' => {
            let mut depth = 0i32;
            let end = rest.char_indices().find_map(|(i, c)| {
                match c {
                    '{' => depth += 1,
                    '}' => depth -= 1,
                    _ => {}
                }
                (depth == 0).then_some(i)
            })?;
            &rest[1..end]
        }
        '"' => &rest[1..1 + rest[1..].find('"')?],
        _ => rest.split([',', '}', '\n']).next()?,
    };
    Some(value.trim().to_string()).filter(|v| !v.is_empty())
}

/// The ASCII letters nearest to a Latin letter ("ß" → "ss", "ø" → "o").
fn ascii(c: char) -> String {
    if c.is_ascii() {
        return c.to_string();
    }
    let lower = c.to_lowercase().next().unwrap_or(c);
    let s = match lower {
        'à'..='å' | 'ā' | 'ă' | 'ą' | 'ǎ' => "a",
        'æ' => "ae",
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => "c",
        'ď' | 'đ' | 'ð' => "d",
        'è'..='ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => "e",
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => "g",
        'ì'..='ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' | 'ǐ' => "i",
        'ĺ' | 'ļ' | 'ľ' | 'ł' => "l",
        'ñ' | 'ń' | 'ņ' | 'ň' => "n",
        'ò'..='ö' | 'ø' | 'ō' | 'ŏ' | 'ő' | 'ǒ' => "o",
        'œ' => "oe",
        'ŕ' | 'ř' => "r",
        'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => "s",
        'ß' => "ss",
        'ţ' | 'ť' | 'ț' => "t",
        'ù'..='ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' | 'ǔ' => "u",
        'ý' | 'ÿ' => "y",
        'ź' | 'ż' | 'ž' => "z",
        'þ' => "th",
        _ => "",
    };
    s.to_string()
}

/// A readable key: the one the knowledge base or the paper's own entry uses,
/// else surname, year and the first telling word of the title
/// (`gabizon2019plonk`). A number is appended when `taken` says no.
pub fn suggest_key(p: &Paper, taken: impl Fn(&str) -> bool) -> String {
    let own = p.bibtex.as_deref().and_then(key_of).filter(|k| KEY.is_match(k) && !k.starts_with("cryptoeprint"));
    for k in p.kb_ref.as_deref().into_iter().chain(own) {
        if !taken(k) {
            return k.to_string();
        }
    }
    const DULL: [&str; 24] = [
        "the", "and", "for", "with", "from", "towards", "toward", "how", "why", "what", "when", "new", "are", "can",
        "non", "via", "its", "some", "more", "using", "into", "over", "under", "about",
    ];
    let surname = p.authors.first().and_then(|a| a.split_whitespace().last()).unwrap_or("");
    let year = p.year().map(|y| y.to_string()).unwrap_or_default();
    let word = p
        .title
        .split(|c: char| !c.is_alphanumeric())
        .find(|w| w.len() >= 3 && w.chars().all(char::is_alphabetic) && !DULL.contains(&w.to_lowercase().as_str()))
        .unwrap_or("paper");
    let base: String = format!("{surname}{year}{word}")
        .chars()
        .map(ascii)
        .collect::<String>()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_lowercase();
    if !taken(&base) {
        return base;
    }
    (2..).map(|n| format!("{base}{n}")).find(|k| !taken(k)).unwrap_or(base)
}

/// Escapes what TeX would trip over, outside mathematics.
fn tex(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut math = false;
    let mut prev = ' ';
    for c in s.chars() {
        if c == '$' && prev != '\\' {
            math = !math;
        }
        if !math && matches!(c, '&' | '%' | '#' | '_') && prev != '\\' {
            out.push('\\');
        }
        out.push(c);
        prev = c;
    }
    out
}

/// A title whose capitals survive styles that lower-case titles: words such
/// as `SNARKs` and `HyperNova` get braces.
fn title(s: &str) -> String {
    tex(s)
        .split(' ')
        .map(|w| {
            let core = w.trim_matches(|c: char| !c.is_alphanumeric());
            let inner_capital = core.chars().skip(1).any(char::is_uppercase);
            if inner_capital && !w.contains(['{', '$', '\\']) {
                w.replacen(core, &format!("{{{core}}}"), 1)
            } else {
                w.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The entry type a venue calls for, and the field that names the venue.
fn venue_kind(venue: &str) -> (&'static str, &'static str) {
    let v = venue.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| v.contains(w));
    if has(&["thesis", "dissertation"]) {
        ("phdthesis", "school")
    } else if has(&[" press", "springer", "wiley"]) {
        ("book", "publisher")
    } else if has(&["eprint", "arxiv", "online", "manuscript", "report", "eccc", "blog", "note"]) {
        ("misc", "howpublished")
    } else if has(&["journal", "transactions", "letters", "trends", "jacm", "j. acm", "sicomp", "communications of"])
        || v.contains("siam j")
        || v == "cic"
        || v.starts_with("cic ")
        || v.contains("theoretical computer science")
    {
        ("article", "journal")
    } else {
        ("inproceedings", "booktitle")
    }
}

/// The BibTeX entry of a paper under `key`: its own, or one built from what
/// is known.
pub fn entry(p: &Paper, key: &str) -> String {
    if let Some(own) = p.bibtex.as_deref().and_then(|b| with_key(b.trim(), key)) {
        return own;
    }
    let mut fields: Vec<(&str, String)> = Vec::new();
    if !p.authors.is_empty() {
        fields.push(("author", p.authors.iter().map(|a| tex(a)).collect::<Vec<_>>().join(" and ")));
    }
    fields.push(("title", title(&p.title)));
    let archive = match (&p.eprint, &p.arxiv) {
        (Some(e), _) => Some(format!("Cryptology {{ePrint}} Archive, Paper {e}")),
        (None, Some(a)) => Some(format!("{{arXiv}}:{a}")),
        _ => None,
    };
    let kind = match p.venue.as_deref().filter(|v| !v.is_empty()) {
        Some(v) => {
            let (kind, name) = venue_kind(v);
            if kind == "misc" && archive.is_some() {
                fields.push(("howpublished", archive.clone().unwrap_or_default()));
            } else {
                fields.push((name, tex(v)));
                if let Some(a) = &archive {
                    fields.push(("note", a.clone()));
                }
            }
            kind
        }
        None => {
            if let Some(a) = &archive {
                fields.push(("howpublished", a.clone()));
            }
            "misc"
        }
    };
    if let Some(y) = p.year() {
        fields.push(("year", y.to_string()));
    }
    if let Some(d) = &p.doi {
        fields.push(("doi", d.clone()));
    }
    let url = p
        .eprint
        .as_deref()
        .map(normalize::eprint_page)
        .or_else(|| p.arxiv.as_deref().map(normalize::arxiv_page))
        .or_else(|| p.url.clone().filter(|_| p.doi.is_none()));
    if let Some(u) = url {
        fields.push(("url", u));
    }
    let width = fields.iter().map(|(n, _)| n.len()).max().unwrap_or(0);
    let body: Vec<String> = fields.iter().map(|(n, v)| format!("  {n:width$} = {{{v}}}")).collect();
    format!("@{kind}{{{key},\n{}\n}}", body.join(",\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plonk() -> Paper {
        Paper {
            title: "PLONK: Permutations over Lagrange-bases & Oecumenical Arguments".into(),
            authors: vec!["Ariel Gabizon".into(), "Zachary J. Williamson".into(), "Oana Ciobotaru".into()],
            eprint: Some("2019/953".into()),
            date: Some("2019-08-21".into()),
            ..Paper::default()
        }
        .finish()
    }

    #[test]
    fn keys() {
        assert_eq!(key_of("@misc{cryptoeprint:2019/953,\n author={A}}"), Some("cryptoeprint:2019/953"));
        assert_eq!(with_key("@misc{old,\n author={A}}", "new").as_deref(), Some("@misc{new,\n author={A}}"));
        assert_eq!(key_of("no entry"), None);
        let p = plonk();
        assert_eq!(suggest_key(&p, |_| false), "gabizon2019plonk");
        assert_eq!(suggest_key(&p, |k| k == "gabizon2019plonk"), "gabizon2019plonk2");
        let k = Paper {
            title: "The Weil Pairing".into(),
            authors: vec!["Michael Klooß".into()],
            date: Some("2024".into()),
            ..Paper::default()
        };
        assert_eq!(suggest_key(&k, |_| false), "klooss2024weil");
        let own = Paper { bibtex: Some("@inproceedings{EC:Groth16, title={X}}".into()), ..plonk() };
        assert_eq!(suggest_key(&own, |_| false), "EC:Groth16");
        // ePrint's own keys are numbers; a readable one is better.
        let ep = Paper { bibtex: Some("@misc{cryptoeprint:2019/953, title={X}}".into()), ..plonk() };
        assert_eq!(suggest_key(&ep, |_| false), "gabizon2019plonk");
        assert_eq!(suggest_key(&Paper { kb_ref: Some("GWC19".into()), ..plonk() }, |_| false), "GWC19");
    }

    #[test]
    fn entries() {
        let e = entry(&plonk(), "GWC19");
        assert_eq!(
            e,
            "@misc{GWC19,\n  author       = {Ariel Gabizon and Zachary J. Williamson and Oana Ciobotaru},\n  \
             title        = {{PLONK}: Permutations over Lagrange-bases \\& Oecumenical Arguments},\n  \
             howpublished = {Cryptology {ePrint} Archive, Paper 2019/953},\n  \
             year         = {2019},\n  url          = {https://eprint.iacr.org/2019/953}\n}"
        );
        let own = Paper { bibtex: Some("@misc{x,\n  title = {Own}\n}".into()), ..plonk() };
        assert_eq!(entry(&own, "k"), "@misc{k,\n  title = {Own}\n}");
        let conf = Paper { venue: Some("EUROCRYPT 2020".into()), ..plonk() };
        let e = entry(&conf, "k");
        assert!(e.starts_with("@inproceedings{k,") && e.contains("booktitle = {EUROCRYPT 2020}"), "{e}");
        assert!(e.contains("note      = {Cryptology {ePrint} Archive, Paper 2019/953}"), "{e}");
        assert_eq!(venue_kind("Journal of Cryptology").0, "article");
        assert_eq!(venue_kind("Cambridge University Press").0, "book");
        assert_eq!(venue_kind("PhD thesis, MIT").0, "phdthesis");
    }

    #[test]
    fn fields() {
        let b = "@misc{k,\n  author = {A {B} C},\n  year = 2016,\n  title = \"T\"\n}";
        assert_eq!(field(b, "author").as_deref(), Some("A {B} C"));
        assert_eq!(field(b, "year").as_deref(), Some("2016"));
        assert_eq!(field(b, "title").as_deref(), Some("T"));
        assert_eq!(field(b, "doi"), None);
    }
}
