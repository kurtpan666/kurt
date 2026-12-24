//! The words of a PDF from its glyphs and rules.
//!
//! [`crate::page`] reports everything a page draws, in order: each glyph
//! with its place and size, and the lines between them. That says more than
//! extracted text does. An accent goes onto its letter, the bar of a
//! fraction is seen (see [`crate::math`]), and so is the box that ends a
//! proof, which LaTeX draws with four lines and no character.

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use lopdf::Document;
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::{canonical_combining_class, compose};

use crate::layout::{Face, Word};
use crate::math::{Ink, Rule, flatten};
use crate::page::{Matrix, Reader};

/// A glyph in reading coordinates: `y` is its baseline, growing downwards.
#[derive(Clone, Debug)]
struct Glyph {
    x0: f64,
    x1: f64,
    y: f64,
    size: f64,
    text: String,
    face: Arc<str>,
    hidden: bool,
}

/// A filled box or a stroked line, in reading coordinates.
#[derive(Clone, Copy, Debug)]
struct Bar {
    x0: f64,
    x1: f64,
    y0: f64,
    y1: f64,
}

#[derive(Clone, Debug)]
enum Mark {
    Glyph(Glyph),
    Bar(Bar),
}

/// More rules than this on a page draw a picture, not text.
const MANY: usize = 3000;

/// What one page draws, in order. Glyphs carry the quarter turn (0 to 3,
/// counterclockwise) they are written at; bars are in the page's own
/// coordinates until the page is turned upright.
pub(crate) struct Sheet {
    /// The edges of the page: left, lower, right, upper.
    pub(crate) media: [f64; 4],
    marks: Vec<(usize, Mark)>,
    bars: usize,
    /// How many glyphs were drawn that nothing says the meaning of.
    lost: usize,
}

impl Default for Sheet {
    fn default() -> Sheet {
        Sheet { media: [0.0, 0.0, 612.0, 792.0], marks: Vec::new(), bars: 0, lost: 0 }
    }
}

/// A point along the line and up from it, for text at a quarter turn.
fn turned(turn: usize, x: f64, y: f64) -> (f64, f64) {
    match turn {
        0 => (x, y),
        1 => (y, -x),
        2 => (-x, -y),
        _ => (-y, x),
    }
}

impl Sheet {
    /// How much has been drawn so far.
    pub(crate) fn len(&self) -> usize {
        self.marks.len()
    }

    /// Draws a glyph; `shape` takes one em of the type to the page.
    pub(crate) fn glyph(&mut self, shape: &Matrix, width: f64, text: &str, face: &Arc<str>, hidden: bool) {
        let Matrix(m @ [ax, ay, cx, cy, x, y]) = *shape;
        let (em, size) = (ax.hypot(ay), cx.hypot(cy));
        if m.iter().any(|v| !v.is_finite()) || !width.is_finite() || size < 0.5 || em < 0.5 {
            return;
        }
        let turn = if ay.abs() < 0.1 * em {
            if ax > 0.0 { 0 } else { 2 }
        } else if ax.abs() < 0.1 * em {
            if ay > 0.0 { 1 } else { 3 }
        } else {
            return;
        };
        if text.is_empty() {
            self.lost += 1;
            return;
        }
        let (along, up) = turned(turn, x, y);
        let text = legible(text);
        let g = Glyph { x0: along, x1: along + width.max(0.0) * em, y: up, size, text, face: face.clone(), hidden };
        self.marks.push((turn, Mark::Glyph(g)));
    }

    /// Draws a line, or a box by two of its corners.
    pub(crate) fn bar(&mut self, p: (f64, f64), q: (f64, f64)) {
        if self.bars < MANY {
            self.bars += 1;
            self.marks.push((0, Mark::Bar(Bar { x0: p.0, x1: q.0, y0: p.1, y1: q.1 })));
        }
    }

    /// Takes a file at its word on what the glyphs drawn since `from` read
    /// as, where it is about a letter or a word and not about a passage.
    pub(crate) fn replace(&mut self, from: usize, says: &str) {
        if says.chars().count() > 8 || says.contains(char::is_whitespace) || from >= self.marks.len() {
            return;
        }
        let span = self.marks.split_off(from);
        let glyphs: Vec<&Glyph> =
            span.iter().filter_map(|m| if let Mark::Glyph(g) = &m.1 { Some(g) } else { None }).collect();
        let Some(&first) = glyphs.first() else { return self.marks.extend(span) };
        if glyphs.iter().any(|g| (g.y - first.y).abs() > 0.1 * first.size) {
            return self.marks.extend(span);
        }
        let x1 = glyphs.iter().map(|g| g.x1).fold(first.x1, f64::max);
        let whole = Glyph { x1, text: legible(says), ..first.clone() };
        let turn = span[0].0;
        self.marks.extend(span.into_iter().filter(|m| matches!(m.1, Mark::Bar(_))));
        if !says.is_empty() {
            self.marks.push((turn, Mark::Glyph(whole)));
        }
    }

    /// What is written the way most of the page is, and the height of the
    /// page. The stamp of a repository in the margin and the labels of an
    /// axis are left out; a table set sideways on a page of its own is read
    /// as it is meant to.
    fn upright(self) -> (Vec<Mark>, f64) {
        let mut turns = [0usize; 4];
        let (mut seen, mut hidden) = (0usize, 0usize);
        for (t, k) in &self.marks {
            if let Mark::Glyph(g) = k {
                turns[*t] += 1;
                *if g.hidden { &mut hidden } else { &mut seen } += 1;
            }
        }
        let main = (0..4).max_by_key(|&t| (turns[t], 3 - t)).unwrap_or(0);
        let [x0, y0, x1, y1] = self.media;
        let corners = [turned(main, x0, y0).1, turned(main, x1, y1).1];
        let (low, top) = (corners[0].min(corners[1]), corners[0].max(corners[1]));
        // Hidden text says what a scanned page shows; elsewhere it only
        // repeats something.
        let shown = |t: usize, g: &Glyph| t == main && !(g.hidden && seen > hidden);
        let marks = self.marks.into_iter().filter_map(|(t, k)| match k {
            Mark::Glyph(g) if shown(t, &g) => Some(Mark::Glyph(Glyph { y: top - g.y, ..g })),
            Mark::Glyph(_) => None,
            Mark::Bar(b) => {
                let (p, q) = (turned(main, b.x0, b.y0), turned(main, b.x1, b.y1));
                Some(Mark::Bar(Bar {
                    x0: p.0.min(q.0),
                    x1: p.0.max(q.0),
                    y0: top - p.1.max(q.1),
                    y1: top - p.1.min(q.1),
                }))
            }
        });
        (marks.collect(), top - low)
    }
}

/// Drops what is drawn a second time in almost the same place, which is how
/// some programs make type bold.
fn once(marks: Vec<Mark>) -> Vec<Mark> {
    // What has been drawn, by the square of the page it is in.
    let square = |v: f64| (v / 3.0).floor() as i64;
    let mut seen: HashMap<(i64, i64), Vec<Glyph>> = HashMap::new();
    let mut fresh = |g: &Glyph| {
        let (i, j) = (square(g.x0), square(g.y));
        let near =
            |p: &Glyph| (p.x0 - g.x0).abs() < 0.08 * g.size && (p.y - g.y).abs() < 0.08 * g.size && p.text == g.text;
        // A damaged file may draw as far away as numbers go.
        let around = (-1..=1).flat_map(|a| (-1..=1).map(move |b| (i.saturating_add(a), j.saturating_add(b))));
        let again = around.filter_map(|c| seen.get(&c)).flatten().any(near);
        if !again {
            seen.entry((i, j)).or_default().push(g.clone());
        }
        !again
    };
    marks.into_iter().filter(|m| if let Mark::Glyph(g) = m { fresh(g) } else { true }).collect()
}

/// The box that ends a proof, open or filled, as a character.
fn tombstones(marks: Vec<Mark>) -> Vec<Mark> {
    let sign = |x0, x1, y, size, text: &str| {
        Mark::Glyph(Glyph { x0, x1, y, size, text: text.into(), face: Arc::default(), hidden: false })
    };
    let mut out: Vec<Mark> = Vec::with_capacity(marks.len());
    let mut i = 0;
    while i < marks.len() {
        let bars: Vec<Bar> =
            marks[i..].iter().take(4).map_while(|m| if let Mark::Bar(b) = m { Some(*b) } else { None }).collect();
        let sides = |b: &Bar| (b.x1 - b.x0, b.y1 - b.y0);
        let small = |v: f64| v > 3.5 && v < 12.0;
        if let [a, _, _, d] = bars[..] {
            let (x0, x1) = bars.iter().fold((f64::MAX, f64::MIN), |r, b| (r.0.min(b.x0), r.1.max(b.x1)));
            let (y0, y1) = bars.iter().fold((f64::MAX, f64::MIN), |r, b| (r.0.min(b.y0), r.1.max(b.y1)));
            let lying = bars.iter().filter(|b| sides(b).1 < 1.2 && sides(b).0 > 0.7 * (x1 - x0)).count();
            let standing = bars.iter().filter(|b| sides(b).0 < 1.2 && sides(b).1 > 0.7 * (y1 - y0)).count();
            if lying == 2 && standing == 2 && small(x1 - x0) && small(y1 - y0) && (a.y1 - d.y1).abs() < y1 - y0 + 1.0 {
                out.push(sign(x0, x1, y1, (y1 - y0) / 0.675, "□"));
                i += 4;
                continue;
            }
        }
        if let Some(b) = bars.first()
            && let (w, h) = sides(b)
            && small(w)
            && small(h)
            && w / h < 1.7
            && h / w < 2.0
        {
            out.push(sign(b.x0, b.x1, b.y1, h / 0.7, "■"));
            i += 1;
            continue;
        }
        out.push(marks[i].clone());
        i += 1;
    }
    out
}

/// Ligatures as letters, TeX's delimiters as such, nothing invisible.
fn legible(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            'ﬀ' => out.push_str("ff"),
            'ﬁ' => out.push_str("fi"),
            'ﬂ' => out.push_str("fl"),
            'ﬃ' => out.push_str("ffi"),
            'ﬄ' => out.push_str("ffl"),
            '\u{AD}' => out.push('-'),
            '∣' => out.push('|'),
            '∥' => out.push('‖'),
            // The pieces of tall brackets: one of them stands for all.
            '⎨' => out.push('{'),
            '⎬' => out.push('}'),
            '⎛' => out.push('('),
            '⎞' => out.push(')'),
            '⎡' => out.push('['),
            '⎤' => out.push(']'),
            '⎧' | '⎩' | '⎪' | '⎫' | '⎭' | '⎝' | '⎜' | '⎠' | '⎟' | '⎣' | '⎢' | '⎦' | '⎥' => {}
            // The slanted and bold letters of formulas are plain letters where
            // the type is not one for mathematics, and read like them.
            '\u{1D400}'..='\u{1D7FF}' if !('𝔸'..='𝕫').contains(&c) && !('𝟘'..='𝟡').contains(&c) => {
                out.extend(std::iter::once(c).nfkc());
            }
            'ℎ' => out.push('h'),
            c => out.extend(crate::layout::visible(c)),
        }
    }
    out
}

/// The combining mark that stands for an accent drawn on its own.
fn mark(s: &str) -> Option<char> {
    let mut it = s.chars();
    let (Some(c), None) = (it.next(), it.next()) else { return None };
    Some(match c {
        '`' | '\u{02CB}' => '\u{0300}',
        '´' | '\u{02CA}' => '\u{0301}',
        'ˆ' | '^' => '\u{0302}',
        '˜' | '~' => '\u{0303}',
        '¯' | '\u{02C9}' => '\u{0304}',
        '˘' => '\u{0306}',
        '˙' => '\u{0307}',
        '¨' => '\u{0308}',
        '˚' => '\u{030A}',
        '˝' => '\u{030B}',
        'ˇ' => '\u{030C}',
        '¸' => '\u{0327}',
        '˛' => '\u{0328}',
        '\u{300}'..='\u{36F}' | '\u{20D7}' => c,
        _ => return None,
    })
}

/// Puts accents onto the letters they are drawn over: TeX draws `˚` and
/// then `a` in the same place for `å`, and a slash and then `=` for `≠`.
/// Two half boxes, one over the other, make the box at the end of a proof.
fn accents(marks: Vec<Mark>) -> Vec<Mark> {
    let over = |a: &Glyph, b: &Glyph| {
        let c = (a.x0 + a.x1) / 2.0;
        let slash = a.text == "\u{338}";
        c > b.x0 - 0.1 * b.size
            && c < b.x1 + 0.2 * b.size
            && (a.y - b.y).abs() < 0.5 * b.size
            && (a.size - b.size).abs() < 0.1 * b.size
            && b.text.chars().next_back().is_some_and(|c| c.is_alphabetic() || (slash && !c.is_whitespace()))
    };
    let put = |b: &mut Glyph, m: char| {
        let letter = match b.text.pop() {
            Some('ı') => 'i',
            Some('ȷ') => 'j',
            Some(c) => c,
            None => return,
        };
        match compose(letter, m) {
            Some(c) => b.text.push(c),
            None => b.text.extend([letter, m]),
        }
    };
    // Of two letters side by side, the one whose middle is nearer has it.
    let off = |a: &Glyph, b: &Glyph| ((a.x0 + a.x1) - (b.x0 + b.x1)).abs();
    let mut out: Vec<Mark> = Vec::with_capacity(marks.len());
    let mut pending: Option<(Glyph, char)> = None;
    let mut marks = marks.into_iter().peekable();
    while let Some(k) = marks.next() {
        let Mark::Glyph(mut g) = k else {
            out.extend(pending.take().map(|(a, _)| Mark::Glyph(a)));
            out.push(k);
            continue;
        };
        if let Some((a, m)) = pending.take() {
            if over(&a, &g) {
                put(&mut g, m);
            } else {
                out.push(Mark::Glyph(a));
            }
        }
        if g.text == "⊔"
            && let Some(Mark::Glyph(b)) = out.last_mut()
            && b.text == "⊓"
            && (b.x0 - g.x0).abs() < 0.1 * g.size
        {
            b.text = "□".into();
            continue;
        }
        match mark(&g.text) {
            Some(m) => {
                let next = match marks.peek() {
                    Some(Mark::Glyph(n)) if over(&g, n) => off(&g, n),
                    _ => f64::INFINITY,
                };
                match out.last_mut() {
                    Some(Mark::Glyph(b)) if over(&g, b) && off(&g, b) <= next => put(b, m),
                    _ => pending = Some((g, m)),
                }
            }
            None => out.push(Mark::Glyph(g)),
        }
    }
    out.extend(pending.map(|(a, _)| Mark::Glyph(a)));
    out
}

/// The widest gap, in ems, that two glyphs of a word have between them. The
/// slant of a variable leaves room before a bracket: `f (x)` is `f(x)`. Some
/// types leave little between a function and a variable, as in `log n`, but
/// these are not of one type.
fn joint(word: &str, next: &str, same_type: bool) -> f64 {
    let closing = next.starts_with([')', ']', '}', ',', '.', ';', '/']);
    let mut letters = word.chars().rev().filter(|c| canonical_combining_class(*c) == 0);
    let letter = letters.next().is_some_and(char::is_alphabetic);
    let variable = letter && letters.next().is_none_or(|c| !c.is_alphanumeric());
    if closing {
        0.25
    } else if variable && next.starts_with(['(', '[']) {
        0.2
    } else if letter && !same_type && next.starts_with(char::is_alphabetic) {
        0.06
    } else {
        0.12
    }
}

/// The signs that TeX puts together from two, as the one they stand for.
fn arrows(text: String) -> String {
    const PAIRS: [(&str, &str); 9] = [
        ("−→", "→"),
        ("-→", "→"),
        ("←−", "←"),
        ("=⇒", "⇒"),
        ("⇐=", "⇐"),
        ("⇐⇒", "⇔"),
        ("←→", "↔"),
        ("↦−→", "↦"),
        ("↦→", "↦"),
    ];
    if !text.contains(['→', '⇒', '←', '⇐']) {
        return text;
    }
    PAIRS.iter().fold(text, |t, (two, one)| t.replace(two, one))
}

/// Joins glyphs into words where nothing but the type itself separates
/// them, and keeps the rules that lie flat.
fn inks(marks: Vec<Mark>) -> Vec<Ink> {
    let mut out: Vec<Ink> = Vec::new();
    let mut open: Option<Glyph> = None;
    // The types used in the word, by the letters in each.
    let mut types: Vec<(Arc<str>, usize)> = Vec::new();
    let close = |open: &mut Option<Glyph>, types: &mut Vec<(Arc<str>, usize)>, out: &mut Vec<Ink>| {
        if let Some(g) = open.take() {
            let main = std::mem::take(types).into_iter().rev().max_by_key(|t| t.1);
            let face = Face(main.map(|t| t.0).unwrap_or_default());
            out.push(Ink::Word(Word { face, ..Word::on(g.x0, g.x1, g.y, g.size, arrows(g.text)) }));
        }
    };
    for k in marks {
        let g = match k {
            Mark::Glyph(g) => g,
            Mark::Bar(b) => {
                close(&mut open, &mut types, &mut out);
                if b.y1 - b.y0 < 1.5 && b.x1 - b.x0 > 2.0 {
                    out.push(Ink::Rule(Rule { x0: b.x0, x1: b.x1, y: (b.y0 + b.y1) / 2.0 }));
                }
                continue;
            }
        };
        if g.text.trim().is_empty() {
            close(&mut open, &mut types, &mut out);
            continue;
        }
        let small = g.text.chars().filter(|c| c.is_alphabetic() && !c.is_uppercase()).count();
        let face = g.face.clone();
        match open.as_mut() {
            Some(w)
                if (g.y - w.y).abs() < 0.05 * w.size
                    && (g.size - w.size).abs() < 0.05 * w.size
                    && g.x0 - w.x1 < joint(&w.text, &g.text, w.face == g.face) * w.size
                    && g.x0 - w.x1 > -0.4 * w.size =>
            {
                w.text.push_str(&g.text);
                w.x1 = w.x1.max(g.x1);
                w.face = g.face;
            }
            _ => {
                close(&mut open, &mut types, &mut out);
                open = Some(g);
            }
        }
        match types.iter_mut().find(|t| t.0 == face) {
            Some(t) => t.1 += small,
            None => types.push((face, small)),
        }
    }
    close(&mut open, &mut types, &mut out);
    out
}

/// The words of every page, in the order they are drawn, and the height of
/// the page.
pub fn pages(doc: &Document) -> Result<Vec<(Vec<Word>, f64)>, String> {
    let mut reader = Reader::new(doc);
    let (mut drawn, mut lost) = (0, 0);
    let mut pages = Vec::new();
    for id in doc.get_pages().into_values() {
        let sheet = catch_unwind(AssertUnwindSafe(|| reader.page(id))).unwrap_or_default();
        lost += sheet.lost;
        let (marks, height) = sheet.upright();
        drawn += marks.iter().filter(|m| matches!(m, Mark::Glyph(_))).count();
        pages.push((flatten(inks(accents(tombstones(once(marks))))), height));
    }
    if 20 * lost > drawn {
        return Err(format!("the file does not say what {lost} of its {} glyphs mean", lost + drawn));
    }
    Ok(pages)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Glyphs of 10 points, each given by its text and its edges.
    fn line(glyphs: &[(&str, f64, f64)]) -> Vec<Mark> {
        let face: Arc<str> = "Times".into();
        glyphs
            .iter()
            .map(|&(text, x0, x1)| {
                let (text, face) = (text.to_string(), face.clone());
                Mark::Glyph(Glyph { x0, x1, y: 100.0, size: 10.0, text, face, hidden: false })
            })
            .collect()
    }

    #[test]
    fn an_accent_goes_to_the_letter_it_is_centred_over() {
        let read = |glyphs: &[(&str, f64, f64)]| {
            let of = |m: Mark| if let Mark::Glyph(g) = m { g.text } else { String::new() };
            accents(line(glyphs)).into_iter().map(of).collect::<String>()
        };
        // "García": the acute accent is drawn between the c and its i, and
        // reaches over both.
        assert_eq!(read(&[("c", 0.0, 4.4), ("´", 4.1, 7.4), ("ı", 4.4, 7.2), ("a", 7.2, 11.6)]), "cía");
        // "Dvořák", and an accent that is drawn after its letter.
        assert_eq!(
            read(&[("o", 0.0, 5.0), ("ˇ", 5.0, 8.3), ("r", 5.0, 8.3), ("´", 8.9, 12.2), ("a", 8.3, 12.7)]),
            "ořá"
        );
        assert_eq!(read(&[("a", 0.0, 4.4), ("¨", 0.5, 3.9), ("b", 4.4, 9.4)]), "äb");
        // One that stands over no letter stays by itself.
        assert_eq!(read(&[("a", 0.0, 4.4), ("´", 14.0, 17.0), ("b", 20.0, 25.0)]), "a´b");
    }
}
