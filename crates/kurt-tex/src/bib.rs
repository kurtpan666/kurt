//! BibTeX files, and how a document names the works it cites.

use std::collections::HashMap;
use std::sync::OnceLock;

use serde::Serialize;
use unicode_normalization::UnicodeNormalization;

use crate::detex::{Context, detex};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct BibItem {
    pub key: String,
    /// What stands for the work in print, as "HILL99" or "4".
    #[serde(skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// Its authors as a sentence names them, as "Goldwasser and Micali".
    #[serde(skip_serializing_if = "String::is_empty")]
    pub who: String,
    /// A one-line citation.
    pub text: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub entry_type: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub authors: Vec<String>,
    /// The last names of the authors, as "van den Berg".
    #[serde(skip)]
    pub surnames: Vec<String>,
    /// The list of authors ends with "and others".
    #[serde(skip)]
    pub others: bool,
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

/// A name as BibTeX takes it apart, "von Last, Jr, First" or "First von
/// Last": the whole of it in reading order, and the last name.
fn person(raw: &str, ctx: &Context) -> (String, String) {
    let clean = |s: &str| detex(s, ctx).split_whitespace().collect::<Vec<_>>().join(" ");
    let raw = raw.trim();
    if raw.starts_with('{') && matching_brace(raw) == Some(raw.len() - 1) {
        // An institution: one name, and one word to what follows.
        let name = clean(raw);
        return (name.clone(), name.replace(' ', "\u{a0}"));
    }
    let parts: Vec<String> = clean(raw).split(',').map(|p| p.trim().to_string()).collect();
    match parts.as_slice() {
        [last, jr, first, ..] => (format!("{first} {last} {jr}").trim().to_string(), last.clone()),
        [last, first] => (format!("{first} {last}").trim().to_string(), last.clone()),
        [name] => {
            let words: Vec<&str> = name.split(' ').collect();
            let von = words.iter().skip(1).position(|w| w.starts_with(char::is_lowercase)).map(|i| i + 1);
            let last = von.unwrap_or(words.len() - 1).min(words.len() - 1);
            (name.clone(), words[last..].join(" "))
        }
        [] => Default::default(),
    }
}

/// Where the brace that opens `s` closes.
fn matching_brace(s: &str) -> Option<usize> {
    let mut depth = 0;
    s.char_indices().find_map(|(i, c)| {
        depth += i32::from(c == '{') - i32::from(c == '}');
        (depth == 0).then_some(i)
    })
}

/// The names of a list, separated by "and" outside braces.
fn names(list: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0;
    let mut start = 0;
    let b = list.as_bytes();
    for (i, c) in b.iter().enumerate() {
        match c {
            b'{' => depth += 1,
            b'}' => depth -= 1,
            b'a' | b'A' if depth == 0 && i > start => {
                let word = b.get(i..i + 3).is_some_and(|w| w.eq_ignore_ascii_case(b"and"));
                if word && b[i - 1].is_ascii_whitespace() && b.get(i + 3).is_some_and(u8::is_ascii_whitespace) {
                    out.push(&list[start..i]);
                    start = i + 3;
                }
            }
            _ => {}
        }
    }
    out.push(&list[start..]);
    out.retain(|n| !n.trim().is_empty());
    out
}

/// A `.bib` file, read once.
#[derive(Debug, Default)]
pub struct Bib {
    items: Vec<BibItem>,
    places: HashMap<String, usize>,
    /// What each entry is found by, its address behind the rest of it, and
    /// how long that rest is. Made when something is first looked for.
    index: OnceLock<Vec<(String, usize)>>,
}

impl Bib {
    /// Of several entries with one key the first counts, as in BibTeX.
    pub fn read(src: &str) -> Bib {
        let items = parse(src);
        let mut places = HashMap::with_capacity(items.len());
        for (i, item) in items.iter().enumerate() {
            places.entry(item.key.clone()).or_insert(i);
        }
        Bib { items, places, index: OnceLock::new() }
    }

    /// The entries in which every word of `wanted` occurs, each with how
    /// well it fits.
    pub fn find(&self, wanted: Wanted) -> impl Iterator<Item = (&BibItem, u32)> {
        self.indexed().filter_map(move |(i, (text, named))| Some((i, wanted.fit(&text[..*named])?)))
    }

    /// The entries that mention one of `phrases`, a title or a number.
    pub fn mentioning(&self, phrases: &[&str]) -> impl Iterator<Item = &BibItem> {
        let phrases: Vec<String> = phrases.iter().map(|p| plain(p)).filter(|p| !p.trim().is_empty()).collect();
        self.indexed().filter(move |(_, (text, _))| phrases.iter().any(|p| text.contains(p.as_str()))).map(|(i, _)| i)
    }

    fn indexed(&self) -> impl Iterator<Item = (&BibItem, &(String, usize))> {
        let entry = |i: &BibItem| {
            let named = i.index();
            let n = named.len();
            (named + " " + &plain(&i.url), n)
        };
        self.items.iter().zip(self.index.get_or_init(|| self.items.iter().map(entry).collect()))
    }

    pub fn items(&self) -> &[BibItem] {
        &self.items
    }

    pub fn get(&self, key: &str) -> Option<&BibItem> {
        self.places.get(key).map(|i| &self.items[*i])
    }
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
        let raw = fields.get("author").or_else(|| fields.get("editor")).map(String::as_str).unwrap_or_default();
        let mut people: Vec<(String, String)> = names(raw).into_iter().map(|n| person(n, &ctx)).collect();
        people.retain(|(name, _)| !name.is_empty());
        let others = people.len() > 1 && people.last().is_some_and(|(name, _)| name == "others");
        if others {
            people.pop();
        }
        let (authors, surnames): (Vec<String>, Vec<String>) = people.into_iter().unzip();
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
        let who = match authors.as_slice() {
            [] => String::new(),
            [one] if !others => one.clone(),
            [one, two] if !others => format!("{one} and {two}"),
            _ => format!("{} et al.", surnames[0]),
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
        out.push(BibItem {
            key,
            label: String::new(),
            who: String::new(),
            text,
            entry_type,
            title,
            authors,
            surnames,
            others,
            year,
            venue,
            url,
            line: entry_line,
        });
    }
    out
}

/// How a document names the works it cites.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Labels {
    shape: Shape,
    /// In the order in which they are cited, not by author.
    as_cited: bool,
    biblatex: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    /// "HILL99"
    Letters,
    /// "Naor, 1991"
    Names,
    /// "4"
    Numbers,
}

impl Labels {
    /// From the style that `\bibliographystyle` names and the options given
    /// to natbib and biblatex, if the document uses them.
    pub fn of(style: Option<&str>, natbib: Option<&str>, biblatex: Option<&str>) -> Labels {
        let named = |options: &str, name: &str| {
            let of = |o: &str| o.split_once('=').filter(|(k, _)| k.trim() == name).map(|(_, v)| v.trim().to_string());
            options.split(',').find_map(of).map(|v| v.trim_matches(['{', '}']).to_lowercase())
        };
        if let Some(options) = biblatex {
            let style = named(options, "style").or_else(|| named(options, "citestyle")).unwrap_or_default();
            let shape = if style.contains("alpha") {
                Shape::Letters
            } else if ["author", "apa", "chicago", "mla", "verbose"].iter().any(|s| style.starts_with(s)) {
                Shape::Names
            } else {
                Shape::Numbers
            };
            let sorting = named(options, "sorting").or_else(|| style.starts_with("ieee").then(|| "none".into()));
            return Labels { shape, as_cited: sorting.as_deref() == Some("none"), biblatex: true };
        }
        let style = style.unwrap_or("alpha").to_lowercase();
        let numbers = natbib.is_some_and(|o| o.split(',').any(|o| matches!(o.trim(), "numbers" | "super")));
        let by_name = ["plainnat", "abbrvnat", "unsrtnat", "apa", "agsm", "dcu", "chicago", "harvard", "named", "acl"];
        let shape = if style.contains("alpha") {
            Shape::Letters
        } else if !numbers && by_name.iter().any(|s| style.starts_with(s)) {
            Shape::Names
        } else {
            Shape::Numbers
        };
        let as_cited = style.starts_with("unsrt") || (style.starts_with("ieeetr") && style != "ieeetrans");
        Labels { shape, as_cited, biblatex: false }
    }

    /// Puts the works cited into the order of the printed list and gives
    /// each its label.
    pub fn put(self, items: &mut [BibItem]) {
        // Letters that several works share are told apart by a, b and c.
        let stem = |i: &BibItem| match self.shape {
            Shape::Letters => i.letters(self.biblatex),
            Shape::Names => i.short_names(),
            Shape::Numbers => String::new(),
        };
        if !self.as_cited {
            items.sort_by_cached_key(|i| {
                let people = i.surnames.iter().zip(&i.authors);
                let people = people.map(|(last, all)| format!("{} {}", plain(last), plain(all)));
                let (people, title) = (people.collect::<Vec<_>>().join("  "), plain(chopped(&i.title)));
                match self.shape {
                    Shape::Letters => [plain(&stem(i)), people, i.year.clone(), title],
                    // Ties stay in the order of citation.
                    Shape::Names => [plain(&stem(i)), i.year.clone(), String::new(), String::new()],
                    Shape::Numbers if self.biblatex => [people, title, i.year.clone(), String::new()],
                    Shape::Numbers => [people, i.year.clone(), title, String::new()],
                }
            });
        }
        for i in items.iter_mut().filter(|i| !i.surnames.is_empty()) {
            i.who = i.short_names();
        }
        if self.shape == Shape::Numbers {
            for (n, i) in items.iter_mut().enumerate() {
                i.label = (n + 1).to_string();
            }
            return;
        }
        let of = |i: &BibItem| (stem(i), if self.shape == Shape::Names { i.year.clone() } else { String::new() });
        let stems: Vec<(String, String)> = items.iter().map(of).collect();
        let mut seen: HashMap<&(String, String), u32> = HashMap::new();
        for s in &stems {
            *seen.entry(s).or_default() += 1;
        }
        let shared: Vec<bool> = stems.iter().map(|s| seen[s] > 1).collect();
        seen.clear();
        for ((i, s), shared) in items.iter_mut().zip(&stems).zip(shared) {
            let n = seen.entry(s).or_default();
            let extra = if shared { char::from_u32('a' as u32 + *n).map(String::from) } else { None };
            *n += 1;
            let (stem, year) = s;
            i.label = match self.shape {
                Shape::Names if !year.is_empty() => format!("{stem}, {year}"),
                _ => stem.clone(),
            } + &extra.unwrap_or_default();
        }
    }
}

/// What a reader types to find a work: words of its key, its authors, its
/// title or its venue, begun or whole.
#[derive(Clone, Debug)]
pub struct Wanted(Vec<String>);

impl Wanted {
    pub fn new(typed: &str) -> Wanted {
        Wanted(plain(typed).split_whitespace().map(String::from).collect())
    }

    /// How well a work with this index fits, if all words occur in it.
    pub fn fit(&self, index: &str) -> Option<u32> {
        self.0.iter().try_fold(0, |sum, w| {
            let at = index.find(w.as_str())?;
            let begins = at == 0 || index.contains(&format!(" {w}"));
            Some(sum + if at == 0 { 4 } else { 1 + 2 * u32::from(begins) })
        })
    }
}

impl BibItem {
    /// The words it is found by, the key first.
    pub fn index(&self) -> String {
        let who = if self.authors.is_empty() { self.text.clone() } else { self.authors.join(" ") };
        plain(&format!("{} {who} {} {} {}", self.key, self.title, self.venue, self.year))
    }

    /// "HILL99", "Nao91", "BBH+18", as the style `alpha` has it, or
    /// biblatex's `alphabetic`.
    fn letters(&self, biblatex: bool) -> String {
        let initials =
            |surname: &String| surname.split([' ', '-', '~']).filter_map(|w| w.chars().next()).collect::<String>();
        let count = self.surnames.len() + usize::from(self.others);
        let first = |s: &str| s.chars().take(3).collect::<String>();
        let names = match self.surnames.as_slice() {
            [] => first(&self.key),
            [one] if !self.others => {
                let i = initials(one);
                if i.chars().count() < 2 || biblatex { first(one) } else { i }
            }
            [one, ..] if biblatex && count > 3 => first(one) + "+",
            all => {
                let shown = if count > 4 { 3 } else { all.len() };
                let more = if self.others || shown < all.len() { "+" } else { "" };
                all.iter().take(shown).map(initials).collect::<String>() + more
            }
        };
        let year: Vec<char> = self.year.chars().filter(|c| c.is_alphanumeric()).collect();
        names + &year[year.len().saturating_sub(2)..].iter().collect::<String>()
    }

    /// "Naor", "Goldwasser and Micali", "Håstad et al."
    fn short_names(&self) -> String {
        match self.surnames.as_slice() {
            [] => self.key.chars().take(3).collect(),
            [one] if !self.others => one.clone(),
            [one, two] if !self.others => format!("{one} and {two}"),
            [one, ..] => format!("{one} et al."),
        }
    }
}

/// Letters without accents, digits and spaces: what BibTeX sorts by, and
/// what names and titles are compared by.
pub fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.nfd() {
        match c {
            'ß' => out.push_str("ss"),
            'æ' | 'Æ' => out.push_str("ae"),
            'œ' | 'Œ' => out.push_str("oe"),
            'ø' | 'Ø' => out.push('o'),
            'ł' | 'Ł' => out.push('l'),
            'đ' | 'Đ' => out.push('d'),
            c if c.is_whitespace() || c == '-' || c == '~' => out.push(' '),
            c if c.is_alphanumeric() => out.extend(c.to_lowercase()),
            _ => {}
        }
    }
    out
}

/// A title without the article it begins with.
fn chopped(title: &str) -> &str {
    ["A ", "An ", "The "].iter().find_map(|a| title.strip_prefix(a)).unwrap_or(title)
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

    /// Names that are hard to take apart; what follows from them is what
    /// BibTeX itself makes of this file with `alpha`, `plain` and `plainnat`.
    const NAMES: &str = r#"
@article{hastad, author={H{\aa}stad, Johan and Impagliazzo, Russell and Levin, Leonid A. and Luby, Michael}, title={A Pseudorandom Generator from any One-way Function}, journal={SICOMP}, year={1999}}
@article{naor, author={Naor, Moni}, title={Bit Commitment Using Pseudorandomness}, journal={JoC}, year={1991}}
@inproceedings{bct, author={Eli Ben-Sasson and Alessandro Chiesa and Eran Tromer and Madars Virza}, title={Succinct Non-Interactive Zero Knowledge}, booktitle={USENIX}, year=2014}
@inproceedings{bbhr, author={Eli Ben-Sasson and Iddo Bentov and Yinon Horesh and Michael Riabzev and Another Person}, title={Scalable}, booktitle={ePrint}, year=2018}
@misc{desantis, author={De Santis, Alfredo and Micali, Silvio and Persiano, Giuseppe}, title={Non-Interactive}, year=1987}
@misc{vdb, author={Jan van den Berg}, title={One}, year=2001}
@misc{vd2, author={van der Waerden, Bartel and Dirk van Dalen}, title={Two}, year=1950}
@misc{oz, author={{\"O}zsu, Tamer}, title={Umlaut}, year=2005}
@misc{gm1, author={Goldwasser, Shafi and Micali, Silvio}, title={The probabilistic encryption}, year=1984}
@misc{gm2, author={Goldwasser, Shafi and Micali, Silvio}, title={Another paper}, year=1984}
@misc{gm3, author={Shafi Goldwasser and Silvio Micali}, title={A third}, year=1984}
@misc{others, author={Boneh, Dan and others}, title={Et}, year=2020}
@misc{others4, author={Boneh, Dan and Shoup, Victor and Katz, Jonathan and Lindell, Yehuda and others}, title={Et}, year=2020}
@misc{team, author={{The Coq Development Team}}, title={Coq}, year=2023}
@misc{king, author={King, Jr, Martin}, title={Jr}, year=1960}
@misc{noauthor, title={No author here}, year=1970}
@misc{noyear, author={Regev, Oded}, title={No year here}}
@misc{li, author={Li, Xin}, title={Short name}, year=2016}
@misc{damgard, author={Ivan Damg{\aa}rd}, title={On sigma}, year=2010}
@misc{single, author={Plato}, title={Dialogues}, year={2000}}
@book{edit, editor={Canetti, Ran}, title={Proceedings}, year={2003}}
@misc{jp, author={Jean-S{\'e}bastien Coron}, title={Exact}, year={2000}}
@misc{oneal, author={O'Neill, Adam and D'Ambrosio, Bruce}, title={Defs}, year={2010}}
@misc{date, author={Groth, Jens}, title={On the size}, year={2016a}}
"#;

    fn listed(style: Labels) -> Vec<(String, String)> {
        let bib = Bib::read(NAMES);
        // In the order in which the test document cites them.
        let cited = "naor hastad bct bbhr desantis vdb vd2 oz gm1 gm2 gm3 others others4 team king noyear li damgard \
                     single edit jp oneal";
        let mut items: Vec<BibItem> = cited.split(' ').map(|k| bib.get(k).unwrap().clone()).collect();
        style.put(&mut items);
        items.into_iter().map(|i| (i.key, i.label)).collect()
    }

    #[test]
    fn labels_as_bibtex_gives_them() {
        let show = |l: Vec<(String, String)>| l.iter().map(|(k, l)| format!("{k}={l}")).collect::<Vec<_>>().join(" ");
        assert_eq!(
            show(listed(Labels::of(Some("alpha"), None, None))),
            "others=B+20 bbhr=BSBH+18 bct=BSCTV14 others4=BSK+20 edit=Can03 jp=Cor00 damgard=Dam10 desantis=DSMP87 \
             gm2=GM84a gm1=GM84b gm3=GM84c hastad=HILL99 king=Kin60 li=Li16 naor=Nao91 oneal=OD10 oz=Özs05 single=Pla00 \
             noyear=Reg team=The23 vdb=vdB01 vd2=vdWvD50"
        );
        let numbers = listed(Labels::of(Some("plain"), None, None));
        let keys: Vec<&str> = numbers.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(
            keys.join(" "),
            "bbhr bct others others4 edit jp damgard desantis gm2 gm1 gm3 hastad king li naor oneal oz single noyear \
             team vdb vd2"
        );
        assert_eq!((numbers[0].1.as_str(), numbers[21].1.as_str()), ("1", "22"));
        let first = |style: Labels| listed(style)[0].0.clone();
        assert_eq!(first(Labels::of(Some("IEEEtran"), None, None)), "naor", "in the order of citation");
        assert_eq!(first(Labels::of(Some("splncs04"), None, None)), "bbhr");
        let names = listed(Labels::of(Some("plainnat"), Some("sort"), None));
        let of = |key: &str| names.iter().find(|(k, _)| k == key).unwrap().1.as_str();
        assert_eq!(of("naor"), "Naor, 1991");
        assert_eq!(of("hastad"), "Håstad et al., 1999");
        assert_eq!(of("vd2"), "van der Waerden and van Dalen, 1950");
        assert_eq!((of("gm1"), of("gm2")), ("Goldwasser and Micali, 1984a", "Goldwasser and Micali, 1984b"));
        assert_eq!(of("noyear"), "Regev");
        // natbib with numbers, and biblatex.
        assert_eq!(listed(Labels::of(Some("plainnat"), Some("sort,numbers"), None))[0].1, "1");
        let latex = listed(Labels::of(None, None, Some("style=alphabetic, backend=biber")));
        let of = |key: &str| latex.iter().find(|(k, _)| k == key).unwrap().1.as_str();
        assert_eq!((of("bct"), of("desantis"), of("li")), ("Ben+14", "DSMP87", "Li16"));
        assert_eq!(first(Labels::of(None, None, Some("sorting=none"))), "naor");
        assert_eq!(first(Labels::of(None, None, Some(""))), "bbhr");
    }

    #[test]
    fn works_are_found_by_their_words() {
        let bib = Bib::read(
            "@misc{GMW87, author={Goldreich, Oded and Micali, Silvio and Wigderson, Avi}, title={How to play}, year=1987}
             @misc{HILL99, author={H{\\aa}stad, Johan}, title={A {PRG} from any One-way Function}, year=1999,
               doi={10.1137/S0097539793244708}}
             @misc{x, author={Way, One}, title={Goldreich 1999}, howpublished={ePrint 2023/573}, year=2023}",
        );
        let find = |q: &str| {
            let mut found: Vec<_> =
                bib.find(Wanted::new(q)).map(|(i, fit)| (std::cmp::Reverse(fit), i.key.as_str())).collect();
            found.sort();
            found.into_iter().map(|(_, k)| k).collect::<Vec<_>>()
        };
        assert_eq!(find("hastad one-way"), ["HILL99"]);
        assert_eq!(find("gold"), ["GMW87", "x"]);
        assert_eq!(find("GMW"), ["GMW87"]);
        assert_eq!(find("2023/573"), ["x"]);
        assert_eq!(find("9793"), [""; 0], "the digits of an address are not looked at");
        assert_eq!(find("").len(), 3);
        let of = |p: &[&str]| bib.mentioning(p).map(|i| i.key.as_str()).collect::<Vec<_>>();
        assert_eq!(of(&["10.1137/S0097539793244708", ""]), ["HILL99"]);
        assert_eq!(of(&["How to Play!", "2023/573"]), ["GMW87", "x"]);
    }

    #[test]
    fn takes_names_apart() {
        let of = |raw: &str| person(raw, &Context::default());
        let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(of("King, Jr, Martin"), pair("Martin King Jr", "King"));
        assert_eq!(of("van den Berg, Jan"), pair("Jan van den Berg", "van den Berg"));
        assert_eq!(of("Jan van den Berg"), pair("Jan van den Berg", "van den Berg"));
        assert_eq!(of("Leonid A. Levin"), pair("Leonid A. Levin", "Levin"));
        let team = "The\u{a0}Coq\u{a0}Development\u{a0}Team";
        assert_eq!(of("{The Coq Development Team}"), pair("The Coq Development Team", team));
        assert_eq!(names("{Barnes and Noble} and Ada And Bert"), ["{Barnes and Noble} ", " Ada ", " Bert"]);
        assert_eq!(names("Anders Andersen and Andy"), ["Anders Andersen ", " Andy"]);
    }
}
