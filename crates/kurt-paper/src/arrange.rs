//! Lines and paragraphs, from words in the order they are drawn.
//!
//! A PDF knows nothing of paragraphs, but TeX draws a page in reading order,
//! column by column and line by line, and what belongs together shows in how
//! it is set: in the gaps between lines, in the indentation, and in the type
//! itself. The words of a theorem are italic, those of the text that follows
//! are not. Running heads are left out, footnotes are marked as asides, and
//! the number of a formula goes to the end of its line.

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;

use crate::layout::{Break, Face, Flow, Layout, Page, Word, body_height, faces, median, render};

/// The text of pages given as words in the order they are drawn, with the
/// height of each page.
pub fn layout(pages: Vec<(Vec<Word>, f64)>) -> Layout {
    let height = pages.first().map_or(792.0, |p| p.1);
    let pages: Vec<Vec<Line>> = pages.into_iter().map(|p| lines(p.0)).collect();
    let look = Look::of(&pages);
    let mut last = Last::default();
    let pages: Vec<Page> = pages.into_iter().map(|p| arrange(p, &look, &mut last)).collect();
    render(&pages, height)
}

struct Line {
    words: Vec<Word>,
}

fn lines(words: Vec<Word>) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    for w in words {
        match lines.last_mut() {
            Some(l) if l.takes(&w) => l.words.push(w),
            _ => lines.push(Line { words: vec![w] }),
        }
    }
    lines
}

impl Line {
    fn h(&self) -> f64 {
        self.words.iter().map(Word::h).fold(0.0, f64::max)
    }
    fn full(&self) -> impl Iterator<Item = &Word> {
        let h = self.h();
        self.words.iter().filter(move |w| w.h() >= 0.85 * h)
    }
    /// The lower edge of the running text of the line.
    fn base(&self) -> f64 {
        median(self.full().map(|w| w.y1).collect()).unwrap_or(0.0)
    }
    fn x0(&self) -> f64 {
        self.words.iter().map(|w| w.x0).fold(f64::INFINITY, f64::min)
    }
    fn x1(&self) -> f64 {
        self.words.iter().map(|w| w.x1).fold(f64::NEG_INFINITY, f64::max)
    }
    /// Whether the next word drawn stands on this line, or is a script of it.
    fn takes(&self, w: &Word) -> bool {
        let Some(last) = self.words.last() else { return true };
        let h = self.h().max(w.h());
        let base = self.base();
        let level = if w.h() >= 0.85 * h && self.h() >= 0.85 * h {
            (w.y1 - base).abs() < 0.3 * h
        } else {
            w.center() > base - 1.45 * h && w.center() < base + 0.35 * h
        };
        level && w.x0 > last.x0 - 0.3 * h && w.x0 - self.x1() < 4.0 * h
    }
    /// The words of the line, as opposed to the signs of its formulas.
    fn prose(&self) -> impl DoubleEndedIterator<Item = &Word> {
        let word = |w: &&Word| {
            let t = w.text.trim_matches(|c: char| ".,;:!?()“”‘’'\"-–—".contains(c));
            t.chars().count() > 1 && t.chars().all(|c| c.is_alphabetic() || "-–'’".contains(c))
        };
        self.words.iter().filter(word)
    }
    /// The type the line ends in: the first of which the words, read from the
    /// end, show enough letters.
    fn tail(&self) -> Option<Face> {
        let mut seen: Vec<(Face, usize)> = Vec::new();
        for w in self.prose().rev().filter(|w| !w.face.0.is_empty()) {
            let k = seen.iter().position(|f| f.0 == w.face).unwrap_or(seen.len());
            if k == seen.len() {
                seen.push((w.face.clone(), 0));
            }
            seen[k].1 += w.letters();
            if seen[k].1 >= 8 {
                return seen.into_iter().nth(k).map(|f| f.0);
            }
        }
        seen.into_iter().max_by_key(|f| f.1).filter(|f| f.1 >= 5).map(|f| f.0)
    }
    fn starts(&self) -> &str {
        self.words.first().map_or("", |w| w.text.as_str())
    }
    fn ends(&self) -> &str {
        self.words.iter().max_by(|a, b| a.x1.total_cmp(&b.x1)).map_or("", |w| w.text.as_str())
    }
    fn letters(&self) -> usize {
        self.words.iter().map(|w| w.text.chars().count()).sum()
    }
    /// Whether the line is set apart as a formula is: in from both sides,
    /// and in the middle or without words. A short paragraph of one line can
    /// look like that, but for its words and its indentation.
    fn shown(&self, left: f64, right: f64, body: f64) -> bool {
        let (before, after) = (self.x0() - left, right - self.x1());
        let wordy = 2 * self.prose().map(|w| w.text.chars().count()).sum::<usize>() > self.letters();
        let middle = (before - after).abs() < 1.5 * body && before > 2.5 * body;
        before > 1.5 * body && after > 0.5 * body && (!wordy || middle)
    }
    /// A footnote begins with a small raised mark.
    fn noted(&self) -> bool {
        let sign = |c: char| c.is_ascii_digit() || "∗*†‡§¶‖".contains(c);
        self.words.len() > 1 && self.words[0].h() < 0.85 * self.h() && self.words[0].text.chars().all(sign)
    }
}

/// What the pages of a document have in common.
struct Look {
    /// The height of the running text, and the distance between its lines.
    body: f64,
    lead: f64,
    text: Face,
    /// Whether a new paragraph is indented.
    indents: bool,
    /// Where the running heads and feet stand.
    head: Option<f64>,
    foot: Option<f64>,
}

impl Look {
    fn of(pages: &[Vec<Line>]) -> Look {
        let body = body_height(pages.iter().flatten().flat_map(|l| &l.words));
        let running = |l: &Line| (l.h() - body).abs() < 0.08 * body && l.words.len() > 3;
        let steps = pages.iter().flat_map(|p| p.windows(2)).filter(|p| running(&p[0]) && running(&p[1]));
        let steps = steps.map(|p| p[1].base() - p[0].base()).filter(|d| *d > 0.9 * body && *d < 2.0 * body);
        let lead = median(steps.collect()).unwrap_or(1.4 * body);

        // The type most of the text is set in.
        let mut all: Vec<(Face, usize)> = Vec::new();
        for (face, n) in pages.iter().flatten().flat_map(|l| faces(l.full())) {
            match all.iter_mut().find(|f| f.0 == face) {
                Some(f) => f.1 += n,
                None => all.push((face, n)),
            }
        }
        let text = all.into_iter().max_by_key(|f| f.1).map(|f| f.0).unwrap_or_default();

        // A line set in between two that begin at the margin.
        let mut indented = 0;
        for p in pages {
            let edges = columns(p, body);
            for i in 1..p.len().saturating_sub(1) {
                let at = |k: usize| p[k].x0() - edges[k].0;
                let below = |k: usize| running(&p[k]) && (p[k].base() - p[k - 1].base() - lead).abs() < 0.2 * lead;
                let set_in = at(i) > 0.8 * body && at(i) < 3.0 * body && !ITEM.is_match(p[i].starts());
                indented +=
                    usize::from(set_in && at(i - 1).abs() < 2.0 && at(i + 1).abs() < 2.0 && below(i) && below(i + 1));
            }
        }

        // A line that stands on the same height on most pages, set apart from
        // the text, belongs to the page and not to the text.
        let edge = |sign: f64| -> Option<f64> {
            let mut found: Vec<(f64, bool)> = Vec::new();
            for p in pages {
                let outermost = p.iter().map(|l| sign * l.base()).fold(f64::INFINITY, f64::min);
                let next = p.iter().map(|l| sign * l.base()).filter(|b| b - outermost > 0.3 * lead);
                let next = next.fold(f64::INFINITY, f64::min);
                found.push((outermost, next - outermost > 1.4 * lead));
            }
            let level = |at: f64| found.iter().filter(move |f| (f.0 - at).abs() < 1.0);
            let at = found.iter().map(|f| f.0).max_by_key(|at| level(*at).count())?;
            let apart = level(at).filter(|f| f.1).count();
            (apart >= 3 && 2 * apart > pages.len() && 4 * apart >= 3 * level(at).count()).then_some(sign * at)
        };
        let (head, foot) = (edge(1.0), edge(-1.0));
        Look { body, lead, text, indents: indented >= 3, head, foot }
    }

    /// Whether a line is a running head or foot.
    fn margin(&self, l: &Line) -> bool {
        [self.head, self.foot].into_iter().flatten().any(|y| (l.base() - y).abs() < 1.0)
    }
}

/// The left and right edge of the column each line stands in: the outermost
/// places where several of the lines above and below it begin and end.
fn columns(lines: &[Line], body: f64) -> Vec<(f64, f64)> {
    let of = |l: &Line| (l.x0(), l.x1());
    let running: Vec<(f64, f64)> = lines.iter().filter(|l| (l.h() - body).abs() < 0.08 * body).map(of).collect();
    let edge = |mut v: Vec<f64>| -> Option<f64> {
        v.sort_by(f64::total_cmp);
        let few = (v.len() / 10).max(3);
        let near = |x: f64| v.partition_point(|y| *y < x + 1.5) - v.partition_point(|y| *y <= x - 1.5);
        v.iter().copied().find(|x| near(*x) >= few).or(v.first().copied())
    };
    // Most lines of a page begin and end where others do.
    let mut known: HashMap<(i64, i64), (f64, f64)> = HashMap::new();
    let find = |(a, b): (f64, f64)| {
        let key = |v: f64| (v * 2.0).round() as i64;
        *known.entry((key(a), key(b))).or_insert_with(|| {
            let beside = || running.iter().filter(move |(c, d)| b.min(*d) - a.max(*c) > 0.5 * (b - a).min(d - c));
            let left = edge(beside().map(|s| s.0).collect()).unwrap_or(a);
            let right = edge(beside().map(|s| -s.1).collect()).unwrap_or(-b);
            (left, -right)
        })
    };
    lines.iter().map(of).map(find).collect()
}

/// What begins an item of a list.
static ITEM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:\d{1,2}[.)]|\(?[0-9a-zA-Z]{1,4}\)|[•∗–—‣◦▪-])$").expect("valid regex"));

/// The number of a formula.
static NUMBER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\((?:[A-Z]\.?)?\d{1,3}(?:\.\d{1,3})*[a-z]?\)$").expect("valid regex"));

/// How the line before was set.
struct Before {
    base: f64,
    h: f64,
    right: f64,
    /// Set in from both sides, as a formula is.
    shown: bool,
}

/// How the text before ends, on this page or the one before.
#[derive(Default)]
struct Last {
    face: Face,
    /// Whether a sentence ends there.
    done: bool,
}

/// Puts the lines of a page into flows.
fn arrange(lines: Vec<Line>, look: &Look, last: &mut Last) -> Page {
    let Look { body, lead, .. } = *look;
    let edges = columns(&lines, body);
    let mut page = Page { drawn: true, ..Page::default() };
    let mut before: Option<Before> = None;
    // The size of the footnote that is being read, and its last line.
    let mut note: Option<(f64, f64)> = None;
    for (l, (left, right)) in lines.into_iter().zip(edges) {
        if look.margin(&l) {
            continue;
        }
        let (h, base) = (l.h(), l.base());
        // Footnotes stand in smaller type below the text.
        let goes_on = note.is_some_and(|(size, y)| (h - size).abs() < 0.08 * size && base > y && base - y < 1.3 * lead);
        if goes_on || (h < 0.95 * body && l.noted()) {
            if !goes_on {
                page.flows.push(Flow { aside: true, blocks: vec![Vec::new()], ..Flow::default() });
            }
            note = Some((h, base));
            push(&mut page, l);
            continue;
        }
        let after_note = note.take().is_some();
        // The number of a formula goes with the formula.
        if let (Some(b), [w]) = (&before, &l.words[..])
            && NUMBER.is_match(&w.text)
            && w.x1 > right - body
            && !after_note
            && base < b.base + 0.5 * lead
            && base > b.base - 8.0 * lead
            && let Some(line) = page.flows.last_mut().and_then(|f| f.blocks.last_mut()).and_then(|b| b.last_mut())
            && line.iter().all(|x| x.x1 < w.x0)
        {
            let down = b.base - base;
            line.push(Word { y0: w.y0 + down, y1: w.y1 + down, ..w.clone() });
            continue;
        }
        let shown = l.shown(left, right, body);
        let running = (h - body).abs() < 0.08 * body;
        // The range of a sum and the like belongs to whatever is around it.
        let script = h < 0.85 * body && l.letters() < 25;
        // The type of the line, next to that of the text before it: whether
        // both are in a type of their own, or the text has gone back to its
        // usual one.
        let types = faces(l.full());
        let all: usize = types.iter().map(|f| f.1).sum();
        let tail = l.tail();
        let share = |of: &Face| types.iter().find(|f| f.0 == *of).map_or(0, |f| f.1);
        let set_off = running && !last.face.0.is_empty() && last.face != look.text;
        let same = set_off && 2 * share(&last.face) > all;
        let back = set_off && !shown && all >= 12 && 2 * share(&look.text) > all && 8 * share(&last.face) < all;
        let fresh = l.starts().starts_with(|c: char| c.is_uppercase() || c.is_ascii_digit() || c == '[');
        // A heading in the type of the statement may come first.
        let apart = before.as_ref().is_some_and(|b| base - b.base > 1.3 * lead);
        let headed = set_off && !shown && last.done && fresh && apart && tail.as_ref() == Some(&look.text);
        let back = (back && (last.done || fresh)) || headed;
        let indented = l.x0() > left + 0.6 * body;
        // Without a gap or a column's end in between, a line goes on where it
        // stands at the margin and new paragraphs do not.
        let margin = look.indents && !indented;
        let gap = |yes: bool| if yes { Break::Gap } else { Break::No };
        let how = match &before {
            // The first line of a page.
            None if back => Break::End,
            None => gap(!(same || margin)),
            Some(b) if script => gap((base - b.base).abs() > 2.0 * lead),
            Some(b) => {
                let down = base - b.base;
                let resized = (h - b.h).abs() > 0.08 * b.h;
                if resized {
                    match (back, same) {
                        (true, _) => Break::End,
                        (_, same) => gap(!same),
                    }
                } else if down < -1.2 * body || l.x0() > b.right {
                    // Another column.
                    if back { Break::End } else { gap(!(same || margin)) }
                } else if down < 1.3 * lead {
                    // Some classes leave no space around a theorem.
                    if back && last.done && indented { Break::End } else { Break::No }
                } else if back {
                    Break::End
                } else if ITEM.is_match(l.starts()) || (same && down < 4.0 * lead) || (b.shown && margin && !shown) {
                    Break::No
                } else if down > 2.6 * lead {
                    gap(last.done || !(shown || b.shown))
                } else {
                    gap(last.done && fresh && !shown)
                }
            }
        };
        if after_note || how != Break::No || page.flows.is_empty() {
            page.flows.push(Flow { after: how, blocks: vec![Vec::new()], ..Flow::default() });
        }
        if running
            && !shown
            && let Some(tail) = tail
        {
            last.face = tail;
        }
        if !script {
            last.done = l.ends().trim_end().ends_with(['.', '?', '!', '□', '■', '∎']);
            before = Some(Before { base, h, right, shown });
        }
        push(&mut page, l);
    }
    page
}

fn push(page: &mut Page, l: Line) {
    if let Some(b) = page.flows.last_mut().and_then(|f| f.blocks.last_mut()) {
        b.push(l.words);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{ASIDE, END};

    /// A line of 10 pt type, its words 3 pt apart.
    fn line(x: f64, base: f64, size: f64, face: &str, text: &str) -> Vec<Word> {
        let mut at = x;
        let word = |t: &str| {
            let w = Word {
                face: Face(face.into()),
                ..Word::on(at, at + 0.5 * size * t.len() as f64, base, size, t.into())
            };
            at = w.x1 + 3.0;
            w
        };
        text.split(' ').map(word).collect()
    }

    fn read(lines: &[(f64, f64, f64, &str, &str)]) -> String {
        let words = lines.iter().flat_map(|l| line(l.0, l.1, l.2, l.3, l.4)).collect();
        layout(vec![(words, 792.0)]).pages.remove(0)
    }

    #[test]
    fn a_statement_ends_where_its_type_does() {
        let text = read(&[
            (72.0, 100.0, 10.0, "Text", "This paragraph is set in the type of the text, as most are."),
            (72.0, 112.0, 10.0, "Text", "It goes on for a second line and that is where it ends."),
            (72.0, 132.0, 10.0, "Italic", "Theorem 1. Every statement is set in a type of its own."),
            (72.0, 144.0, 10.0, "Italic", "Another line of it."),
            (72.0, 164.0, 10.0, "Italic", "A second paragraph belongs to the statement as well."),
            (72.0, 184.0, 10.0, "Text", "Here the text goes on, and nothing in it is stated any more."),
            (72.0, 196.0, 10.0, "Text", "One more line of the text, to show what most of it is like."),
        ]);
        let end = text.find(END).expect("the end of the statement is marked");
        assert!(text[..end].contains("A second paragraph"), "{text}");
        assert!(text[end..].contains("Here the text goes on"), "{text}");
        assert_eq!(text.matches(END).count(), 1);
    }

    #[test]
    fn formulas_keep_their_numbers_and_notes_stand_aside() {
        let mut words = Vec::new();
        for k in 0..6 {
            words.extend(line(
                72.0,
                100.0 + 12.0 * f64::from(k),
                10.0,
                "Text",
                "These words of the running text fill the whole width of it",
            ));
        }
        words.extend(line(200.0, 180.0, 10.0, "Math", "a = b + c"));
        words.extend(line(376.0, 180.0, 10.0, "Text", "(4)"));
        words.extend(line(72.0, 200.0, 10.0, "Text", "where the running text goes on below that formula, as it is"));
        words.extend(line(72.0, 700.0, 6.0, "Text", "1"));
        words.extend(line(76.0, 703.0, 8.0, "Text", "A note at the foot of the page."));
        let text = layout(vec![(words, 792.0)]).pages.remove(0);
        assert!(text.contains("a = b + c\t(4)\nwhere the running"), "{text}");
        assert!(text.lines().last().unwrap().starts_with(ASIDE), "{text}");
    }
}
