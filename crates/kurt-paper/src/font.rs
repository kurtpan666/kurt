//! Fonts: what the codes in the strings of a page mean, and how wide they
//! are.
//!
//! A code has a meaning by the map a file gives for copying text, by the
//! name of its glyph, or by the encoding of old. Files leave out any of the
//! three, and give maps that are wrong; what cannot be read is left out,
//! and never stops the reading.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

use lopdf::{Dictionary, Document, Object};

use crate::lexer::{Lexer, Token};

/// The character of a glyph name.
static NAMES: LazyLock<HashMap<&'static str, char>> = LazyLock::new(|| {
    let mut names = HashMap::new();
    for l in include_str!("glyphnames.txt").lines().filter(|l| !l.starts_with('#')) {
        let mut parts = l.split(' ');
        if let Some(c) = parts.next().and_then(|h| u32::from_str_radix(h, 16).ok()).and_then(char::from_u32) {
            names.extend(parts.map(|n| (n, c)));
        }
    }
    names
});

/// The first 128 codes of TeX's text fonts, for bitmap fonts without names.
const TEX: &str = "ΓΔΘΛΞΠΣΥΦΨΩﬀﬁﬂﬃﬄıȷ`´ˇ˘¯˚¸ßæœøÆŒØ-!”#$%&’()*+,-./0123456789:;¡=¿?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[“]ˆ˙‘abcdefghijklmnopqrstuvwxyz–—˝˜¨";
/// Codes from 0x80 of Windows' and of the Mac's Latin alphabet.
const WINDOWS: &str = "€ ‚ƒ„…†‡ˆ‰Š‹Œ Ž  ‘’“”•–—˜™š›œ žŸ";
const MAC: &str = "ÄÅÇÉÑÖÜáàâäãåçéèêëíìîïñóòôöõúùûü†°¢£§•¶ß®©™´¨≠ÆØ∞±≤≥¥µ∂∑∏π∫ªºΩæø¿¡¬√ƒ≈∆«»… ÀÃÕŒœ–—“”‘’÷◊ÿŸ⁄€‹›ﬁﬂ‡·‚„‰ÂÊÁËÈÍÎÏÌÓÔ ÒÚÛÙıˆ˜¯˘˙˚¸˝˛ˇ";
/// Codes from 0xA0 of Adobe's standard encoding.
const STANDARD: &str =
    " ¡¢£⁄¥ƒ§¤'“«‹›ﬁﬂ –†‡· ¶•‚„”»…‰ ¿ `´ˆ˜¯˘˙¨ ˚¸ ˝˛ˇ—                Æ ª    ŁØŒº     æ   ı  łøœß    ";

/// The widths of the printable ASCII characters in the two families that
/// files may use without giving their widths.
const HELVETICA: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556, 556, 556,
    556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833,
    722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556,
    556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334,
    260, 334, 584,
];
const TIMES: [u16; 95] = [
    250, 333, 408, 500, 500, 833, 778, 180, 333, 333, 500, 564, 250, 333, 250, 278, 500, 500, 500, 500, 500, 500, 500,
    500, 500, 500, 278, 278, 564, 564, 564, 444, 921, 722, 667, 667, 722, 611, 556, 722, 722, 333, 389, 722, 611, 889,
    722, 722, 556, 722, 667, 556, 611, 722, 722, 944, 722, 722, 611, 333, 278, 333, 469, 500, 333, 444, 500, 444, 500,
    444, 333, 500, 500, 278, 278, 500, 278, 778, 500, 500, 500, 500, 333, 389, 278, 500, 500, 722, 500, 500, 444, 480,
    200, 480, 541,
];

/// Follows references to what they name.
pub(crate) fn resolve<'a>(doc: &'a Document, o: &'a Object) -> &'a Object {
    doc.dereference(o).map_or(&Object::Null, |r| r.1)
}

pub(crate) fn lookup<'a>(doc: &'a Document, d: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
    d.get(key).ok().map(|o| resolve(doc, o)).filter(|o| !o.is_null())
}

pub(crate) fn number(o: &Object) -> Option<f64> {
    o.as_float().ok().map(f64::from)
}

fn stream(doc: &Document, d: &Dictionary, key: &[u8]) -> Option<Vec<u8>> {
    lookup(doc, d, key)?.as_stream().ok()?.get_plain_content().ok()
}

/// How the bytes of a string make up codes.
enum Codes {
    /// One byte each.
    Single,
    /// Two bytes each.
    Double,
    /// By ranges of codes of one length: the length, the first and the last.
    Ranges(Vec<(usize, u32, u32)>),
}

pub(crate) struct Font {
    /// The name of the typeface, without the mark of a subset.
    pub(crate) name: Arc<str>,
    codes: Codes,
    text: HashMap<u32, String>,
    /// Widths in ems.
    widths: HashMap<u32, f64>,
    width: f64,
    /// What a font size of one makes an em: something else than one only for
    /// fonts drawn by the file itself.
    pub(crate) em: f64,
}

impl Font {
    pub(crate) fn read(doc: &Document, d: &Dictionary) -> Font {
        let kind = lookup(doc, d, b"Subtype").and_then(|o| o.as_name().ok()).unwrap_or(b"");
        let map = stream(doc, d, b"ToUnicode").map(|s| to_unicode(&s)).unwrap_or_default();
        let name = lookup(doc, d, b"BaseFont").and_then(|o| o.as_name().ok()).unwrap_or(b"");
        let name = String::from_utf8_lossy(name);
        let name = name.split_once('+').filter(|p| p.0.len() == 6).map_or(&*name, |p| p.1).to_string();
        if kind == b"Type0" { Font::composite(doc, d, name, map) } else { Font::simple(doc, d, name, map, kind) }
    }

    fn simple(doc: &Document, d: &Dictionary, name: String, map: HashMap<u32, String>, kind: &[u8]) -> Font {
        let descriptor = lookup(doc, d, b"FontDescriptor").and_then(|o| o.as_dict().ok());
        let names = encoding(doc, d, descriptor);
        let mut text = HashMap::new();
        for code in 0..=255u32 {
            let own = map.get(&code).filter(|s| sensible(s)).cloned();
            let read = own.or_else(|| match &names[code as usize] {
                Meaning::Name(n) => glyph(&name, n),
                Meaning::Char(c) => Some(c.to_string()),
                Meaning::Unknown => None,
            });
            if let Some(t) = read {
                text.insert(code, double_struck(&name, t));
            }
        }
        let first = lookup(doc, d, b"FirstChar").and_then(|o| o.as_i64().ok()).unwrap_or(0);
        let given = lookup(doc, d, b"Widths").and_then(|o| o.as_array().ok());
        let mut widths: HashMap<u32, f64> = given
            .into_iter()
            .flatten()
            .enumerate()
            .filter_map(|(i, w)| Some((u32::try_from(first + i as i64).ok()?, number(resolve(doc, w))? / 1000.0)))
            .collect();
        let missing = descriptor.and_then(|d| lookup(doc, d, b"MissingWidth")).and_then(number).unwrap_or(0.0);
        let mut em = 1.0;
        if kind == b"Type3" {
            let matrix = lookup(doc, d, b"FontMatrix").and_then(|o| o.as_array().ok());
            let unit = matrix.and_then(|m| number(resolve(doc, m.first()?))).unwrap_or(0.001).abs();
            // Most programs draw such a font so that its size means what it
            // does elsewhere. Where the letters turn out much too wide or
            // too narrow for that, they say how large an em is.
            let ratios = widths.iter().filter_map(|(c, w)| {
                let c = text.get(c).and_then(|t| t.chars().next()).filter(char::is_ascii_lowercase)?;
                Some(w * 1000.0 / f64::from(TIMES[c as usize - 32]))
            });
            let letters = crate::layout::median(ratios.filter(|r| *r > 0.0).collect());
            let widest = widths.values().fold(0.0, |a: f64, w| a.max(*w));
            let size = letters.unwrap_or(widest) * 1000.0 * unit;
            em = if (if letters.is_some() { 0.65..1.5 } else { 0.25..1.6 }).contains(&size) { 1.0 } else { size };
            if em > 0.0 {
                widths.values_mut().for_each(|w| *w *= 1000.0 * unit / em);
            }
        } else if widths.is_empty() {
            let lower = name.to_lowercase();
            let table = if lower.contains("times") || lower.contains("serif") { &TIMES } else { &HELVETICA };
            let fixed = lower.contains("courier") || lower.contains("mono");
            for c in 32..127u32 {
                let w = if fixed { 600 } else { table[c as usize - 32] };
                widths.insert(c, f64::from(w) / 1000.0);
            }
            return Font {
                name: name.into(),
                codes: Codes::Single,
                text,
                widths,
                width: if fixed { 0.6 } else { 0.5 },
                em,
            };
        }
        Font { name: name.into(), codes: Codes::Single, text, widths, width: missing / 1000.0, em }
    }

    fn composite(doc: &Document, d: &Dictionary, name: String, map: HashMap<u32, String>) -> Font {
        let below = lookup(doc, d, b"DescendantFonts").and_then(|o| o.as_array().ok()).and_then(|a| a.first());
        let below = below.and_then(|o| resolve(doc, o).as_dict().ok());
        let mut utf16 = false;
        // Which glyph a code names; most often the code is its number.
        let mut glyphs: Vec<(u32, u32, u32)> = Vec::new();
        let codes = match lookup(doc, d, b"Encoding") {
            Some(Object::Stream(s)) => {
                let map = s.get_plain_content().map(|s| code_map(&s)).unwrap_or_default();
                glyphs = map.1;
                if map.0.is_empty() { Codes::Double } else { Codes::Ranges(map.0) }
            }
            Some(Object::Name(n)) if n.starts_with(b"Identity") => Codes::Double,
            Some(Object::Name(n)) => {
                let n = String::from_utf8_lossy(n);
                utf16 = n.contains("UCS2") || n.contains("UTF16");
                if utf16 { Codes::Double } else { Codes::Ranges(vec![(1, 0, 0x80), (2, 0x8100, 0xFFFF)]) }
            }
            _ => Codes::Double,
        };
        let glyph_of =
            |code: u32| glyphs.iter().find(|g| g.0 <= code && code <= g.1).map_or(code, |g| g.2 + (code - g.0));
        // Widths are given by glyph: `first [w w w]` or `first last w`.
        let mut by_glyph: HashMap<u32, f64> = HashMap::new();
        let list = below.and_then(|b| lookup(doc, b, b"W")).and_then(|o| o.as_array().ok());
        let list: Vec<&Object> = list.into_iter().flatten().map(|o| resolve(doc, o)).collect();
        let mut i = 0;
        while let (Some(first), Some(next)) = (list.get(i).and_then(|o| o.as_i64().ok()), list.get(i + 1)) {
            let Ok(first) = u32::try_from(first) else { break };
            if let Ok(run) = next.as_array() {
                let run = run.iter().filter_map(|w| number(resolve(doc, w)));
                by_glyph.extend(run.enumerate().map(|(k, w)| (first + k as u32, w / 1000.0)));
                i += 2;
            } else {
                let last = next.as_i64().ok().and_then(|n| u32::try_from(n).ok()).unwrap_or(first);
                let w = list.get(i + 2).and_then(|w| number(w)).unwrap_or(1000.0) / 1000.0;
                by_glyph.extend((first..=last.min(first.saturating_add(0xFFFF))).map(|g| (g, w)));
                i += 3;
            }
        }
        let width = below.and_then(|b| lookup(doc, b, b"DW")).and_then(number).unwrap_or(1000.0) / 1000.0;
        let widths = if glyphs.is_empty() {
            by_glyph
        } else {
            let codes = glyphs.iter().flat_map(|g| g.0..=g.1.min(g.0 + 0xFFFF));
            codes.filter_map(|c| Some((c, *by_glyph.get(&glyph_of(c))?))).collect()
        };
        let mut text: HashMap<u32, String> =
            map.into_iter().filter(|(_, s)| sensible(s)).map(|(c, s)| (c, double_struck(&name, s))).collect();
        if utf16 && text.is_empty() {
            text = (0x20..0xFFFFu32).filter_map(|c| Some((c, char::from_u32(c)?.to_string()))).collect();
        }
        Font { name: name.into(), codes, text, widths, width, em: 1.0 }
    }

    /// The codes of a string, each with the number of its bytes.
    pub(crate) fn split(&self, s: &[u8]) -> Vec<(u32, usize)> {
        let code = |b: &[u8]| b.iter().fold(0u32, |c, b| c << 8 | u32::from(*b));
        match &self.codes {
            Codes::Single => s.iter().map(|b| (u32::from(*b), 1)).collect(),
            Codes::Double => s.chunks(2).map(|b| (code(b), b.len())).collect(),
            Codes::Ranges(ranges) => {
                let mut out = Vec::new();
                let mut rest = s;
                while !rest.is_empty() {
                    let fits = |n: usize| {
                        let c = code(&rest[..n]);
                        ranges.iter().any(|r| r.0 == n && r.1 <= c && c <= r.2).then_some((c, n))
                    };
                    let shortest = ranges.iter().map(|r| r.0).min().unwrap_or(1).clamp(1, rest.len());
                    let (c, n) = (1..=rest.len().min(4)).find_map(fits).unwrap_or((code(&rest[..shortest]), shortest));
                    out.push((c, n));
                    rest = &rest[n..];
                }
                out
            }
        }
    }

    pub(crate) fn width(&self, code: u32) -> f64 {
        self.widths.get(&code).copied().unwrap_or(self.width)
    }

    pub(crate) fn text(&self, code: u32) -> &str {
        self.text.get(&code).map_or("", String::as_str)
    }
}

/// What a file says of a code.
#[derive(Clone)]
enum Meaning {
    Unknown,
    Name(String),
    Char(char),
}

fn table(name: &[u8]) -> Vec<Meaning> {
    let (from, high) = match name {
        b"WinAnsiEncoding" => (0x80, WINDOWS),
        b"MacRomanEncoding" => (0x80, MAC),
        _ => (0xA0, STANDARD),
    };
    let mut t: Vec<Meaning> = (0..=255u8)
        .map(|c| match c {
            0x20..=0x7E => Meaning::Char(c as char),
            0xA0.. if name == b"WinAnsiEncoding" => Meaning::Char(c as char),
            _ => Meaning::Unknown,
        })
        .collect();
    for (i, c) in high.chars().enumerate().filter(|(_, c)| *c != ' ') {
        if let Some(m) = t.get_mut(from + i) {
            *m = Meaning::Char(c);
        }
    }
    if from == 0xA0 {
        t[0x27] = Meaning::Char('’');
        t[0x60] = Meaning::Char('‘');
    }
    t
}

/// The meaning of each code by the names of glyphs: those the file lists,
/// and below them those of the font program or of a common alphabet.
fn encoding(doc: &Document, font: &Dictionary, descriptor: Option<&Dictionary>) -> Vec<Meaning> {
    let given = lookup(doc, font, b"Encoding");
    let base = match given {
        Some(Object::Name(n)) => Some(n.as_slice()),
        Some(Object::Dictionary(d)) => lookup(doc, d, b"BaseEncoding").and_then(|o| o.as_name().ok()),
        _ => None,
    };
    let own = || {
        let d = descriptor?;
        stream(doc, d, b"FontFile")
            .map(|f| type1_names(&f))
            .or_else(|| stream(doc, d, b"FontFile3").map(|f| cff_names(&f)))
            .filter(|t| t.iter().any(|m| !matches!(m, Meaning::Unknown)))
    };
    let mut t = match base {
        Some(b) => table(b),
        None => own().unwrap_or_else(|| {
            let symbols = lookup(doc, font, b"Subtype").and_then(|o| o.as_name().ok()) == Some(b"TrueType");
            table(if symbols { b"WinAnsiEncoding" } else { b"StandardEncoding" })
        }),
    };
    if let Some(list) = given.and_then(|o| o.as_dict().ok()).and_then(|d| lookup(doc, d, b"Differences")) {
        let mut code = 0usize;
        for o in list.as_array().into_iter().flatten().map(|o| resolve(doc, o)) {
            match o {
                Object::Name(n) => {
                    if let Some(m) = t.get_mut(code) {
                        *m = Meaning::Name(String::from_utf8_lossy(n).into_owned());
                    }
                    code += 1;
                }
                o => code = o.as_i64().ok().and_then(|n| usize::try_from(n).ok()).unwrap_or(code),
            }
        }
    }
    t
}

/// The encoding in the readable part of a Type 1 font: `dup 65 /A put`.
fn type1_names(program: &[u8]) -> Vec<Meaning> {
    let clear = program.windows(5).position(|w| w == b"eexec").unwrap_or(program.len());
    let at = program[..clear].windows(9).position(|w| w == b"/Encoding");
    let mut t = vec![Meaning::Unknown; 256];
    let mut tokens = Lexer::new(&program[at.map_or(clear, |a| a + 9)..clear]).peekable();
    if tokens.peek() == Some(&Token::Word(b"StandardEncoding")) {
        return table(b"StandardEncoding");
    }
    while let Some(k) = tokens.next() {
        match k {
            Token::Word(b"dup") => {
                if let (Some(Token::Number(c)), Some(Token::Name(n))) = (tokens.next(), tokens.next())
                    && let Some(m) = t.get_mut(c as usize)
                    && n != b".notdef"
                {
                    *m = Meaning::Name(String::from_utf8_lossy(&n).into_owned());
                }
            }
            Token::Word(b"def") => break,
            _ => {}
        }
    }
    t
}

fn cff_names(program: &[u8]) -> Vec<Meaning> {
    let read = || {
        let font = cff_parser::Table::parse(program)?;
        let name = |c: u8| {
            let g = font.glyph_index(c).filter(|g| g.0 > 0)?;
            font.glyph_name(g).map(|n| Meaning::Name(n.to_string()))
        };
        Some((0..=255u8).map(|c| name(c).unwrap_or(Meaning::Unknown)).collect())
    };
    std::panic::catch_unwind(read).ok().flatten().unwrap_or_else(|| vec![Meaning::Unknown; 256])
}

/// The text a glyph name stands for.
fn glyph(font: &str, name: &str) -> Option<String> {
    if name == ".notdef" {
        return None;
    }
    // The symbols of LaTeX's own small font have numbers for names.
    if font.to_ascii_uppercase().starts_with("LASY") {
        let own = [
            ("a1", "⊲"),
            ("a2", "⊴"),
            ("a3", "⊳"),
            ("a4", "⊵"),
            ("a48", "℧"),
            ("a49", "⋈"),
            ("a50", "□"),
            ("a51", "◇"),
            ("a59", "⇝"),
            ("a60", "⊏"),
            ("a61", "⊐"),
        ];
        return own.iter().find(|p| p.0 == name).map(|p| p.1.to_string());
    }
    let known = |n: &str| match n.chars().next() {
        Some(c) if c.is_ascii_alphabetic() && n.len() == 1 => Some(c),
        _ => NAMES.get(n).copied(),
    };
    let code = |h: &str| u32::from_str_radix(h, 16).ok().and_then(char::from_u32);
    let part = |n: &str| -> Option<char> {
        // `uni2200`, `u1D53D`
        if let Some(h) = n.strip_prefix("uni").filter(|h| h.len() >= 4) {
            return code(h.get(..4)?);
        }
        if let Some(c) = n.strip_prefix('u').filter(|h| (4..=6).contains(&h.len())).and_then(code) {
            return Some(c);
        }
        if let Some(c) = known(n) {
            return Some(c);
        }
        // Sizes, small capitals and old figures: `parenleftBig`, `Asmall`.
        for end in ["display", "text", "bigg", "Bigg", "big", "Big", "oldstyle", "small"] {
            if let Some(c) = n.strip_suffix(end).and_then(known) {
                return Some(if end == "small" { c.to_ascii_lowercase() } else { c });
            }
        }
        // Doubled letters, as some fonts name them: `bbZ`.
        n.strip_prefix("bb").filter(|r| r.len() == 1).and_then(|r| struck(r.chars().next()?))
    };
    // `f_f_i` is a ligature, `a.sc` a variant.
    let stem = name.split('.').next().filter(|s| !s.is_empty())?;
    let parts: Option<String> = stem.split('_').map(part).collect();
    parts.or_else(|| {
        // Bitmap fonts number their glyphs: `a65`.
        let digits = stem.trim_start_matches(|c: char| c.is_ascii_alphabetic());
        let n: usize = digits.parse().ok().filter(|_| stem.len() - digits.len() <= 2)?;
        TEX.chars().nth(n).map(String::from)
    })
}

fn struck(c: char) -> Option<char> {
    Some(match c {
        'C' => 'ℂ',
        'H' => 'ℍ',
        'N' => 'ℕ',
        'P' => 'ℙ',
        'Q' => 'ℚ',
        'R' => 'ℝ',
        'Z' => 'ℤ',
        'A'..='Y' => char::from_u32(0x1D538 + (c as u32 - 'A' as u32))?,
        '1' => '𝟙',
        _ => return None,
    })
}

/// The letters of a blackboard font are more than letters.
fn double_struck(font: &str, text: String) -> String {
    let upper = font.to_ascii_uppercase();
    if !["MSBM", "BBOLD", "BBM", "DSROM", "DSSS", "YMSB", "TXSYB", "PXSYB", "NEWTXBB"]
        .iter()
        .any(|f| upper.starts_with(f))
    {
        return text;
    }
    let mut it = text.chars();
    match (it.next(), it.next()) {
        (Some(c), None) => struck(c).unwrap_or(c).to_string(),
        _ => text,
    }
}

/// Whether a map gives text for a code, and not a gap or a private sign.
fn sensible(s: &str) -> bool {
    !s.is_empty() && !s.chars().any(|c| c == '\u{FFFD}' || c.is_control() || ('\u{E000}'..='\u{F8FF}').contains(&c))
}

fn code(b: &[u8]) -> u32 {
    b.iter().take(4).fold(0, |c, b| c << 8 | u32::from(*b))
}

/// The map from codes to text that a file gives for copying.
fn to_unicode(map: &[u8]) -> HashMap<u32, String> {
    let read = |units: &[u16]| String::from_utf16_lossy(units);
    let units = |b: &[u8]| -> Vec<u16> {
        if let [one] = b {
            vec![u16::from(*one)]
        } else {
            b.as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes(*c)).collect()
        }
    };
    let mut out = HashMap::new();
    let mut tokens = Lexer::new(map);
    while let Some(t) = tokens.next() {
        match t {
            Token::Word(b"beginbfchar") => {
                while let Some(Token::Text(from)) = tokens.next() {
                    match tokens.next() {
                        Some(Token::Text(to)) => out.insert(code(&from), read(&units(&to))),
                        Some(Token::Name(n)) => {
                            glyph("", &String::from_utf8_lossy(&n)).and_then(|s| out.insert(code(&from), s))
                        }
                        _ => break,
                    };
                }
            }
            Token::Word(b"beginbfrange") => {
                while let (Some(Token::Text(a)), Some(Token::Text(b))) = (tokens.next(), tokens.next()) {
                    let (a, b) = (code(&a), code(&b).min(code(&a).saturating_add(0xFFFF)));
                    match tokens.next() {
                        Some(Token::Text(to)) => {
                            let first = units(&to);
                            for k in 0..=b.saturating_sub(a) {
                                let mut u = first.clone();
                                // The last sign counts up, except for a mark
                                // that only says which form is meant.
                                let at = u.iter().rposition(|c| !(0xFE00..=0xFE0F).contains(c));
                                if let Some(c) = at.and_then(|i| u.get_mut(i)) {
                                    *c = c.wrapping_add(k as u16);
                                }
                                out.insert(a + k, read(&u));
                            }
                        }
                        Some(Token::Open) => {
                            let list = tokens.by_ref().take_while(|t| *t != Token::Close);
                            for (k, t) in list.enumerate() {
                                if let Token::Text(to) = t {
                                    out.insert(a + k as u32, read(&units(&to)));
                                }
                            }
                        }
                        _ => break,
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// The code ranges of a map from codes to glyphs, and the glyphs.
#[allow(clippy::type_complexity)]
fn code_map(map: &[u8]) -> (Vec<(usize, u32, u32)>, Vec<(u32, u32, u32)>) {
    let (mut ranges, mut glyphs) = (Vec::new(), Vec::new());
    let mut tokens = Lexer::new(map);
    while let Some(t) = tokens.next() {
        match t {
            Token::Word(b"begincodespacerange") => {
                while let (Some(Token::Text(a)), Some(Token::Text(b))) = (tokens.next(), tokens.next()) {
                    ranges.push((a.len(), code(&a), code(&b)));
                }
            }
            Token::Word(b"begincidrange") => {
                while let (Some(Token::Text(a)), Some(Token::Text(b))) = (tokens.next(), tokens.next()) {
                    let Some(Token::Number(g)) = tokens.next() else { break };
                    glyphs.push((code(&a), code(&b), g as u32));
                }
            }
            Token::Word(b"begincidchar") => {
                while let (Some(Token::Text(a)), Some(Token::Number(g))) = (tokens.next(), tokens.next()) {
                    glyphs.push((code(&a), code(&a), g as u32));
                }
            }
            _ => {}
        }
    }
    (ranges, glyphs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_say_what_a_glyph_is() {
        let read = |n: &str| glyph("CMSY10", n).unwrap_or_default();
        for (name, text) in [
            ("A", "A"),
            ("summationdisplay", "∑"),
            ("parenleftBigg", "("),
            ("precedesequal", "⪯"),
            ("epsilon1", "ϵ"),
            ("uni2208", "∈"),
            ("u1D53D", "𝔽"),
            ("f_f_i", "ffi"),
            ("a.sc", "a"),
            ("Asmall", "a"),
            ("zerooldstyle", "0"),
            ("bbZ", "ℤ"),
            ("a65", "A"),
            ("a12", "ﬁ"),
            ("nosuchname", ""),
        ] {
            assert_eq!(read(name), text, "{name}");
        }
        assert_eq!(glyph("LASY10", "a50").as_deref(), Some("□"));
        assert_eq!(double_struck("MSBM10", "F".into()), "𝔽");
        assert_eq!(double_struck("CMR10", "F".into()), "F");
    }

    #[test]
    fn maps_for_copying() {
        let m = to_unicode(
            b"2 beginbfchar <01> <0066 0066> <02> <D835DD3D> endbfchar \
              3 beginbfrange <10> <12> <0041> <20> <21> [<03B1> <03B2>] <30> <31> <27E8FE01> endbfrange",
        );
        let read = |c: u32| m[&c].as_str();
        assert_eq!((read(1), read(2), read(0x11), read(0x12)), ("ff", "𝔽", "B", "C"));
        assert_eq!((read(0x20), read(0x21), read(0x31)), ("α", "β", "⟩\u{FE01}"));
    }

    #[test]
    fn the_encoding_of_a_type_1_font() {
        let t = type1_names(
            b"%!PS\n/Encoding 256 array\n0 1 255 {1 index exch /.notdef put} for\ndup 11 /ff put\ndup 180 /visiblespace put\nreadonly def\ncurrentfile eexec\x80\x81/Encoding",
        );
        assert!(matches!(&t[11], Meaning::Name(n) if n == "ff"));
        assert!(matches!(&t[12], Meaning::Unknown));
        assert!(matches!(table(b"StandardEncoding")[0xAE], Meaning::Char('ﬁ')));
        assert!(matches!(table(b"StandardEncoding")[0xD0], Meaning::Char('—')));
        assert!(matches!(table(b"StandardEncoding")[0xFB], Meaning::Char('ß')));
        assert!(matches!(table(b"WinAnsiEncoding")[0x93], Meaning::Char('“')));
        assert!(matches!(table(b"MacRomanEncoding")[0xDE], Meaning::Char('ﬁ')));
        assert_eq!(TEX.chars().count(), 128);
    }
}
