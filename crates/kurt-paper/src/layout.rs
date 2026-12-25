//! Page text written from words and the places they stand in, whether Kurt
//! read those itself ([`crate::glyphs`]) or `pdftotext -bbox-layout` did.
//!
//! Plain text extraction flattens mathematics: `Adv^{prg}_G(D_1)` comes out
//! as `Advprg` on one line and `G (D1 )` on the next, and `2^{-n}` as `2-n`.
//! For a cryptography paper that loses the very bounds a proof is about.
//! Boxes keep the size and the baseline of every run of glyphs, so a
//! superscript (smaller, raised) and a subscript (smaller, lowered) can be
//! told apart from the text around them and written back as `^{...}` and
//! `_{...}`.
//!
//! The same boxes give two more things plain text lacks: the title (the
//! largest type at the top of the first page) and section headings whose
//! number stands at a distance from their words.

use std::sync::{Arc, LazyLock};

use regex::Regex;

#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
    pub text: String,
    pub(crate) face: Face,
}

/// A typeface, by the name its file gives it: italics are a face of their
/// own. Poppler's boxes do not say.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Face(pub(crate) Arc<str>);

/// The faces used in a line, each with the number of small letters set in it.
pub(crate) fn faces<'a>(words: impl Iterator<Item = &'a Word>) -> Vec<(Face, usize)> {
    let mut out: Vec<(Face, usize)> = Vec::new();
    for w in words.filter(|w| !w.face.0.is_empty()) {
        match out.iter_mut().find(|f| f.0 == w.face) {
            Some(f) => f.1 += w.letters(),
            None => out.push((w.face.clone(), w.letters())),
        }
    }
    out
}

impl Word {
    pub(crate) fn h(&self) -> f64 {
        self.y1 - self.y0
    }
    pub(crate) fn center(&self) -> f64 {
        (self.y0 + self.y1) / 2.0
    }
    /// The number of its small letters: capitals and digits look alike in
    /// the types of a formula and of a text.
    pub(crate) fn letters(&self) -> usize {
        self.text.chars().filter(|c| c.is_alphabetic() && !c.is_uppercase()).count()
    }

    /// A word of a type size on a baseline, in the box of a common text
    /// font.
    pub(crate) fn on(x0: f64, x1: f64, base: f64, size: f64, text: String) -> Word {
        Word { x0, y0: base - 0.7 * size, x1, y1: base + 0.2 * size, text, face: Face::default() }
    }
    /// The type size of a word made with [`Word::on`].
    pub(crate) fn size(&self) -> f64 {
        self.h() / 0.9
    }
    /// The baseline of a word made with [`Word::on`].
    pub(crate) fn base(&self) -> f64 {
        self.y1 - 0.2 * self.size()
    }
}

/// What lies between a stretch of text and the one before it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Break {
    /// Nothing: the paragraph goes on in the next column, say.
    No,
    /// A gap: perhaps another paragraph.
    #[default]
    Gap,
    /// The end of a statement: its italics go back to the type of the text.
    End,
}

/// A stretch of text with no paragraph set apart in it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Flow {
    pub(crate) after: Break,
    /// A footnote: it interrupts what it stands below.
    pub(crate) aside: bool,
    /// Blocks, each a list of lines.
    pub(crate) blocks: Vec<Vec<Vec<Word>>>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Page {
    pub(crate) flows: Vec<Flow>,
    /// The boxes come from the type itself, see [`render_line`].
    pub(crate) drawn: bool,
}

/// Stands alone on a line where the type says that a statement is over.
pub(crate) const END: char = '\u{2029}';
/// Begins the lines of a footnote.
pub(crate) const ASIDE: char = '\u{2028}';
/// A gap in a line that sets apart what is on both sides of it, such as two
/// authors, or a formula and its number.
pub(crate) const APART: char = '\t';

/// What the word boxes of a document give.
#[derive(Clone, Debug, Default)]
pub struct Layout {
    pub pages: Vec<String>,
    /// The largest type at the top of the first page.
    pub title: Option<String>,
}

static WORD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"<word xMin="([-\d.]+)" yMin="([-\d.]+)" xMax="([-\d.]+)" yMax="([-\d.]+)">(.*?)</word>"#)
        .expect("valid regex")
});

fn unescape(s: &str) -> String {
    let s = s
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&");
    s.chars().filter_map(visible).collect()
}

/// TeX's extensible delimiters (cmex) come out as control characters.
pub(crate) fn visible(c: char) -> Option<char> {
    match c as u32 {
        0x00 | 0x10 | 0x12 => Some('('),
        0x01 | 0x11 | 0x13 => Some(')'),
        0x02 | 0x14 => Some('['),
        0x03 | 0x15 => Some(']'),
        0x04 => Some('⌊'),
        0x05 => Some('⌋'),
        0x06 => Some('⌈'),
        0x07 => Some('⌉'),
        0x08 | 0x1A => Some('{'),
        0x09 | 0x1B => Some('}'),
        0x0A | 0x1C => Some('⟨'),
        0x0B | 0x1D => Some('⟩'),
        0x0C => Some('|'),
        0x0D => Some('‖'),
        n if n < 0x20 || n == 0x7F => None,
        _ => Some(c),
    }
}

/// Delimiters are set at every size; they are never scripts.
fn delimiter(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| "()[]{}|‖⟨⟩⌊⌋⌈⌉".contains(c))
}

fn parse(xml: &str) -> Vec<Page> {
    let mut pages: Vec<Page> = Vec::new();
    for raw in xml.lines() {
        let l = raw.trim_start();
        if l.starts_with("<page ") {
            pages.push(Page::default());
        } else if l.starts_with("<flow") {
            if let Some(p) = pages.last_mut() {
                p.flows.push(Flow::default());
            }
        } else if l.starts_with("<block") {
            if let Some(f) = pages.last_mut().and_then(|p| p.flows.last_mut()) {
                f.blocks.push(Vec::new());
            }
        } else if l.starts_with("<line") {
            if let Some(b) = pages.last_mut().and_then(|p| p.flows.last_mut()).and_then(|f| f.blocks.last_mut()) {
                b.push(Vec::new());
            }
        } else if let Some(c) = WORD.captures(l) {
            let num = |i: usize| c[i].parse::<f64>().unwrap_or(0.0);
            let w =
                Word { x0: num(1), y0: num(2), x1: num(3), y1: num(4), text: unescape(&c[5]), face: Face::default() };
            if w.text.trim().is_empty() {
                continue;
            }
            let block = pages.last_mut().and_then(|p| p.flows.last_mut()).and_then(|f| f.blocks.last_mut());
            if let Some(line) = block.and_then(|b| b.last_mut()) {
                line.push(w);
            }
        }
    }
    pages
}

/// The most common height among the words of a set, weighted by length:
/// the size of the running text.
pub(crate) fn body_height<'a>(words: impl Iterator<Item = &'a Word>) -> f64 {
    let mut hist: Vec<(i64, usize)> = Vec::new();
    for w in words {
        let k = (w.h() * 4.0).round() as i64;
        let n = w.text.chars().count();
        match hist.iter_mut().find(|(h, _)| *h == k) {
            Some(e) => e.1 += n,
            None => hist.push((k, n)),
        }
    }
    hist.into_iter().max_by_key(|&(h, n)| (n, -h)).map(|(h, _)| h as f64 / 4.0).unwrap_or(10.0)
}

pub(crate) fn median(mut v: Vec<f64>) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    Some(v[v.len() / 2])
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Pos {
    Normal,
    Sup,
    Sub,
}

/// Marks that are written as they are even when set as a script.
fn verbatim_script(s: &str) -> bool {
    s.chars().all(|c| matches!(c, '′' | '″' | '‴' | '\'' | '∗' | '*' | '†' | '‡' | '§' | '¶' | ',' | '.'))
}

pub(crate) fn wrap(s: &str) -> String {
    let mut it = s.chars();
    match (it.next(), it.next()) {
        (Some(c), None) if c.is_alphanumeric() => c.to_string(),
        _ => format!("{{{s}}}"),
    }
}

/// One line of text from its words, scripts included. `drawn`: the boxes
/// come from the type itself, so that small brackets are part of a script.
/// (In Poppler's boxes a tall bracket can look small.)
pub(crate) fn render_line(words: &mut [Word], drawn: bool) -> String {
    let h = words.iter().map(Word::h).fold(0.0, f64::max);
    // The running text of the line: the words close to its tallest size.
    let base = words.iter().filter(|w| w.h() >= 0.85 * h).map(|w| w.center());
    let mid = median(base.collect()).unwrap_or(0.0);
    let pos = |w: &Word| -> Pos {
        if w.h() >= 0.85 * h || (!drawn && delimiter(&w.text)) {
            return Pos::Normal;
        }
        let d = w.center() - mid;
        if d < -0.15 * h {
            Pos::Sup
        } else if d > 0.12 * h {
            Pos::Sub
        } else {
            Pos::Normal
        }
    };
    words.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    // Stacked scripts start at the same x: the superscript is written first.
    for k in 1..words.len() {
        if (words[k].x0 - words[k - 1].x0).abs() < 0.5 && words[k].center() < words[k - 1].center() {
            words.swap(k, k - 1);
        }
    }
    let mut out = String::new();
    // Where the last word ended, and whether it was a script.
    let mut prev: Option<(f64, bool)> = None;
    let mut i = 0;
    while i < words.len() {
        if pos(&words[i]) == Pos::Normal {
            let w = &words[i];
            if let Some((x1, script)) = prev {
                let gap = (w.x0 - x1) / h;
                let first = w.text.chars().next().unwrap_or(' ');
                let glued = gap < 0.12
                    || (gap < 0.28 && ")]},.;:/".contains(first))
                    || (gap < 0.22 && script && "([".contains(first));
                // TeX sets authors at least two ems apart.
                if gap > 1.9 {
                    out.push(APART);
                } else if !glued {
                    out.push(' ');
                }
            }
            out.push_str(&w.text);
            prev = Some((w.x1, false));
            i += 1;
            continue;
        }
        // A run of scripts: everything small up to a gap or a full-size word.
        let mut j = i + 1;
        let mut end = words[i].x1;
        let mut size = words[i].h();
        while let Some(w) = words.get(j) {
            // An index within a script may stand level with the line.
            let nested = w.h() < 0.85 * size && w.x0 - end < 0.12 * h;
            if w.x0 - end > 0.5 * h || (pos(w) == Pos::Normal && !nested) {
                break;
            }
            end = end.max(w.x1);
            size = size.max(w.h());
            j += 1;
        }
        for (raised, mut group) in split(&words[i..j], mid) {
            let text = render_line(&mut group, drawn);
            if text.trim().is_empty() {
                continue;
            }
            // A script that stands apart from what precedes it is still
            // attached: a lone `^{prg}` would mean nothing.
            if !verbatim_script(&text) {
                out.push(if raised { '^' } else { '_' });
                out.push_str(&wrap(&text));
            } else {
                out.push_str(&text);
            }
        }
        prev = Some((end, true));
        i = j;
    }
    out
}

/// A run of scripts as superscript and subscript, in the order they begin.
/// Smaller type is an index of the script it stands nearest to.
fn split(run: &[Word], mid: f64) -> Vec<(bool, Vec<Word>)> {
    let size = run.iter().map(Word::h).fold(0.0, f64::max);
    let mut groups: Vec<(bool, Vec<Word>)> = Vec::new();
    for w in run.iter().filter(|w| w.h() >= 0.85 * size) {
        let raised = w.center() < mid;
        match groups.iter_mut().find(|g| g.0 == raised) {
            Some(g) => g.1.push(w.clone()),
            None => groups.push((raised, vec![w.clone()])),
        }
    }
    let levels: Vec<f64> = groups.iter().map(|g| g.1[0].center()).collect();
    for w in run.iter().filter(|w| w.h() < 0.85 * size) {
        let near = (0..levels.len())
            .min_by(|&a, &b| (w.center() - levels[a]).abs().total_cmp(&(w.center() - levels[b]).abs()));
        if let Some(k) = near {
            groups[k].1.push(w.clone());
        }
    }
    groups
}

/// Puts the words of script-only lines into the line they belong to:
/// pdftotext often makes a line of its own for a raised `prg`.
fn regroup(lines: &[Vec<Word>], body: f64) -> Vec<Vec<Word>> {
    let is_script = |l: &Vec<Word>| !l.is_empty() && l.iter().all(|w| w.h() < 0.85 * body);
    let mut main: Vec<Vec<Word>> = lines.iter().filter(|l| !is_script(l)).cloned().collect();
    if main.is_empty() {
        return lines.to_vec();
    }
    for l in lines.iter().filter(|l| is_script(l)) {
        for w in l {
            // The nearest line whose vertical extent the word overlaps.
            let best = main
                .iter()
                .enumerate()
                .map(|(i, m)| {
                    let top = m.iter().map(|x| x.y0).fold(f64::INFINITY, f64::min);
                    let bot = m.iter().map(|x| x.y1).fold(f64::NEG_INFINITY, f64::max);
                    let left = m.iter().map(|x| x.x0).fold(f64::INFINITY, f64::min);
                    let right = m.iter().map(|x| x.x1).fold(f64::NEG_INFINITY, f64::max);
                    let dy = if w.center() < top {
                        top - w.center()
                    } else if w.center() > bot {
                        w.center() - bot
                    } else {
                        0.0
                    };
                    let dx = if w.x1 < left - body {
                        left - w.x1
                    } else if w.x0 > right + 2.0 * body {
                        w.x0 - right
                    } else {
                        0.0
                    };
                    (i, dy + dx)
                })
                .min_by(|a, b| a.1.total_cmp(&b.1));
            match best {
                Some((i, d)) if d < 0.6 * body => main[i].push(w.clone()),
                _ => main.push(vec![w.clone()]),
            }
        }
    }
    // pdftotext sometimes starts a new line on the same baseline, after a
    // subscript that hangs lower than its neighbours: join them again.
    let baseline = |l: &Vec<Word>| {
        let full: Vec<f64> = l.iter().filter(|w| w.h() >= 0.85 * body).map(|w| w.y1).collect();
        median(if full.is_empty() { l.iter().map(|w| w.y1).collect() } else { full }).unwrap_or(0.0)
    };
    main.sort_by(|a, b| baseline(a).total_cmp(&baseline(b)));
    let mut merged: Vec<Vec<Word>> = Vec::new();
    for l in main {
        if let Some(prev) = merged.last_mut()
            && (baseline(prev) - baseline(&l)).abs() < 0.3 * body
            && !l.iter().any(|w| {
                prev.iter()
                    .any(|p| w.x0 < p.x1 - 0.5 && p.x0 < w.x1 - 0.5 && w.h() >= 0.85 * body && p.h() >= 0.85 * body)
            })
        {
            prev.extend(l);
            continue;
        }
        merged.push(l);
    }
    merged
}

static SECTION_NUMBER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:\d{1,2}(?:\.\d{1,2}){0,3}|[A-H](?:\.\d{1,2}){0,3})\.?$").expect("valid regex"));

fn bottom(line: &[Word]) -> f64 {
    line.iter().map(|w| w.y1).fold(f64::NEG_INFINITY, f64::max)
}

fn render_page(page: &Page) -> String {
    let all = page.flows.iter().flat_map(|f| &f.blocks).flatten().flatten();
    let body = body_height(all);
    // Each flow as lines of words; a flow that holds only a section number
    // is joined to the heading on its baseline.
    let mut flows: Vec<(&Flow, Vec<Vec<Word>>)> = Vec::new();
    for flow in &page.flows {
        let mut lines: Vec<Vec<Word>> = Vec::new();
        for block in &flow.blocks {
            if page.drawn {
                lines.extend(block.iter().cloned());
            } else {
                lines.extend(regroup(block, body));
            }
        }
        lines.retain(|l| !l.is_empty());
        if lines.is_empty() {
            continue;
        }
        if let Some((_, prev)) = flows.last_mut()
            && prev.len() == 1
            && prev[0].len() == 1
            && SECTION_NUMBER.is_match(prev[0][0].text.trim())
            && (bottom(&prev[0]) - bottom(&lines[0])).abs() < 0.3 * body
            && prev[0][0].x1 < lines[0][0].x0
        {
            let number = prev.remove(0);
            flows.pop();
            let mut first = number;
            first.append(&mut lines[0]);
            lines[0] = first;
        }
        flows.push((flow, lines));
    }
    let mut out = String::new();
    for (i, (flow, lines)) in flows.iter_mut().enumerate() {
        match flow.after {
            Break::End => {
                out.push(END);
                out.push('\n');
            }
            Break::Gap if i > 0 || page.drawn => out.push('\n'),
            _ => {}
        }
        for line in lines.iter_mut() {
            if flow.aside {
                out.push(ASIDE);
            }
            out.push_str(&render_line(line, page.drawn));
            out.push('\n');
        }
    }
    out
}

/// The title: the lines in the largest type in the top half of the first
/// page, when that type is clearly larger than the running text.
fn title(page: &Page, height: f64) -> Option<String> {
    let all: Vec<&Word> = page.flows.iter().flat_map(|f| &f.blocks).flatten().flatten().collect();
    let body = body_height(all.iter().copied());
    let lines: Vec<&Vec<Word>> = page
        .flows
        .iter()
        .flat_map(|f| &f.blocks)
        .flatten()
        .filter(|l| {
            !l.is_empty()
                && bottom(l) < height * 0.5
                && l.iter().all(|w| w.x1 - w.x0 > 0.0)
                && !l.first().is_some_and(|w| w.text.starts_with("arXiv"))
                && l.iter().any(|w| w.text.chars().filter(|c| c.is_alphabetic()).count() >= 2)
        })
        .collect();
    let size = |l: &Vec<Word>| median(l.iter().map(Word::h).collect()).unwrap_or(0.0);
    let top = lines.iter().map(|l| size(l)).fold(0.0, f64::max);
    if top < 1.15 * body {
        return None;
    }
    let mut parts: Vec<String> = Vec::new();
    let mut last: Option<f64> = None;
    for l in lines.iter().filter(|l| (size(l) - top).abs() < 0.1 * top) {
        let y = bottom(l);
        // Only consecutive lines: a second heading in the same type further
        // down is not part of the title.
        if last.is_some_and(|p| y - p > 2.5 * top) {
            break;
        }
        last = Some(y);
        let mut words = (*l).clone();
        parts.push(render_line(&mut words, page.drawn));
    }
    let t = parts.join(" ").split_whitespace().collect::<Vec<_>>().join(" ");
    (t.chars().filter(|c| c.is_alphabetic()).count() >= 4).then_some(t)
}

/// The text of pages, with the height of the first.
pub(crate) fn render(pages: &[Page], height: f64) -> Layout {
    Layout { title: pages.first().and_then(|p| title(p, height)), pages: pages.iter().map(render_page).collect() }
}

/// Rebuilds the text of every page from `pdftotext -bbox-layout` output.
pub fn from_bbox(xml: &str) -> Option<Layout> {
    static PAGE_H: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"<page width="[\d.]+" height="([\d.]+)""#).expect("valid regex"));
    let heights: Vec<f64> = PAGE_H.captures_iter(xml).map(|c| c[1].parse().unwrap_or(792.0)).collect();
    let pages = parse(xml);
    if pages.is_empty() {
        return None;
    }
    Some(render(&pages, heights.first().copied().unwrap_or(792.0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(x0: f64, y0: f64, x1: f64, y1: f64, t: &str) -> Word {
        Word { x0, y0, x1, y1, text: t.into(), face: Face::default() }
    }

    #[test]
    fn scripts_are_written_back() {
        // Adv^{hide}(A) ≤ Adv^{prg}_G(D_1), as pdftotext boxes it.
        let mut line = vec![
            w(213.786, 399.358, 231.726, 409.045, "Adv"),
            w(231.877, 396.892, 246.405, 403.970, "hide"),
            w(246.905, 399.358, 264.100, 409.045, "(A)"),
            w(267.130, 398.747, 275.615, 409.045, "≤"),
            w(278.645, 399.358, 296.585, 409.045, "Adv"),
            w(296.736, 396.089, 307.996, 403.167, "prg"),
            w(296.736, 404.919, 302.381, 411.997, "G"),
            w(308.616, 399.358, 321.273, 409.045, "(D"),
            w(321.273, 403.033, 325.507, 410.111, "1"),
            w(326.005, 399.358, 330.247, 409.045, ")"),
        ];
        assert_eq!(render_line(&mut line, false), "Adv^{hide}(A) ≤ Adv^{prg}_G(D_1)");
    }

    #[test]
    fn stray_script_lines_rejoin_their_line() {
        let body = 9.687;
        let block = vec![
            vec![w(361.672, 396.089, 372.932, 403.167, "prg")],
            vec![
                w(343.581, 399.358, 361.521, 409.045, "Adv"),
                w(361.672, 404.919, 367.317, 411.997, "G"),
                w(373.551, 399.358, 386.209, 409.045, "(D"),
                w(386.209, 403.033, 390.443, 410.111, "2"),
                w(390.941, 399.358, 398.214, 409.045, ")."),
            ],
        ];
        let mut lines = regroup(&block, body);
        assert_eq!(lines.len(), 1);
        assert_eq!(render_line(&mut lines[0], false), "Adv^{prg}_G(D_2).");
    }

    #[test]
    fn primes_stay_primes() {
        let mut line =
            vec![w(0.0, 0.0, 8.0, 10.0, "A"), w(8.0, -1.0, 10.0, 6.0, "′"), w(13.0, 0.0, 20.0, 10.0, "wins")];
        assert_eq!(render_line(&mut line, false), "A′ wins");
    }
}
