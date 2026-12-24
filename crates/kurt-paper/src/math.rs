//! Formulas written back as one line of text.
//!
//! A formula is set in two dimensions: a fraction above and below its bar,
//! the range of a sum under it, a root under a line, tall brackets hung from
//! their top. Drawn in the order TeX sets them, the words and rules around a
//! formula say which is which, so `q²` over `2ⁿ` comes out as `q^2/2^n` and
//! not as three lines.

use crate::layout::{Word, render_line, wrap};

/// A horizontal line, in reading coordinates.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Rule {
    pub x0: f64,
    pub x1: f64,
    pub y: f64,
}

/// What is drawn on a page, in the order it is drawn.
#[derive(Clone, Debug)]
pub(crate) enum Ink {
    Word(Word),
    Rule(Rule),
}

/// How far the axis of formulas, on which fractions are centred, lies above
/// the baseline.
const AXIS: f64 = 0.25;

/// The words of a page with its formulas on one line each.
pub(crate) fn flatten(inks: Vec<Ink>) -> Vec<Word> {
    let mut rules: Vec<(usize, Rule)> =
        inks.iter().enumerate().filter_map(|(i, k)| if let Ink::Rule(r) = k { Some((i, *r)) } else { None }).collect();
    // A fraction within another is read before the one around it.
    rules.sort_by(|a, b| (a.1.x1 - a.1.x0).total_cmp(&(b.1.x1 - b.1.x0)));
    let mut slots: Vec<Option<Ink>> = inks.into_iter().map(Some).collect();
    for (i, r) in rules {
        slots[i] = match root(&slots, i, r).or_else(|| fraction(&slots, i, r)) {
            Some((word, used)) => {
                for k in used {
                    slots[k] = None;
                }
                Some(Ink::Word(word))
            }
            None => None,
        };
    }
    let words = slots.into_iter().flatten().filter_map(|k| if let Ink::Word(w) = k { Some(w) } else { None });
    limits(hang(binomials(words.collect())))
}

/// The words next to slot `i` in one direction, as long as they satisfy
/// `belongs`.
fn beside(slots: &[Option<Ink>], i: usize, forward: bool, belongs: impl Fn(&Word) -> bool) -> Vec<usize> {
    let mut out = Vec::new();
    let mut k = i;
    loop {
        k = if forward { k + 1 } else { k.wrapping_sub(1) };
        match slots.get(k) {
            Some(None) => continue,
            Some(Some(Ink::Word(w))) if belongs(w) => out.push(k),
            _ => break,
        }
    }
    if !forward {
        out.reverse();
    }
    out
}

fn word(slots: &[Option<Ink>], i: usize) -> &Word {
    match &slots[i] {
        Some(Ink::Word(w)) => w,
        _ => unreachable!("only words are collected"),
    }
}

/// The text of some words that stand on one line; nothing when they do not.
fn one_line(slots: &[Option<Ink>], ks: &[usize]) -> Option<(String, Word)> {
    let mut words = limits(hang(ks.iter().map(|&k| word(slots, k).clone()).collect()));
    let size = words.iter().map(Word::size).fold(0.0, f64::max);
    let main: Vec<&Word> = words.iter().filter(|w| w.size() > 0.85 * size).collect();
    let base = main.first()?.base();
    if main.iter().any(|w| (w.base() - base).abs() > 0.3 * size) {
        return None;
    }
    let x0 = words.iter().map(|w| w.x0).fold(f64::INFINITY, f64::min);
    let x1 = words.iter().map(|w| w.x1).fold(f64::NEG_INFINITY, f64::max);
    let text = render_line(&mut words, true);
    Some((text, Word::on(x0, x1, base, size, String::new())))
}

/// Whether a text can stand beside a slash or under a root as it is.
fn atom(s: &str) -> bool {
    let mut depth = 0i32;
    for (i, c) in s.chars().enumerate() {
        match c {
            '(' | '[' | '{' | '⟨' | '⌈' | '⌊' => depth += 1,
            ')' | ']' | '}' | '⟩' | '⌉' | '⌋' => depth -= 1,
            _ if depth > 0 => {}
            '+' | '/' | '·' | '×' | '=' | '±' | ' ' | ',' => return false,
            '-' | '−' | '–' if i > 0 => return false,
            _ => {}
        }
    }
    true
}

fn enclosed(s: &str) -> String {
    if atom(s) { s.to_string() } else { format!("({s})") }
}

fn root(slots: &[Option<Ink>], i: usize, r: Rule) -> Option<(Word, Vec<usize>)> {
    let sign = *beside(slots, i, false, |_| true).last()?;
    let s = word(slots, sign);
    if !s.text.ends_with('√') || (s.x1 - r.x0).abs() > 0.25 * s.size() {
        return None;
    }
    let under = beside(slots, i, true, |w| {
        let em = w.size();
        w.x0 > r.x0 - 0.3 * em && w.x1 < r.x1 + 0.3 * em && w.base() > r.y && w.base() - r.y < 3.5 * em.max(s.size())
    });
    let (text, at) = one_line(slots, &under)?;
    let before = s.text.strip_suffix('√').unwrap_or("");
    let w = Word::on(s.x0, r.x1, at.base(), at.size(), format!("{before}√{}", enclosed(&text)));
    let mut used = under;
    used.push(sign);
    Some((w, used))
}

fn fraction(slots: &[Option<Ink>], i: usize, r: Rule) -> Option<(Word, Vec<usize>)> {
    let within = |w: &Word| w.x0 > r.x0 - 0.3 * w.size() && w.x1 < r.x1 + 0.3 * w.size();
    let over =
        beside(slots, i, false, |w| within(w) && w.base() < r.y + 0.1 * w.size() && r.y - w.base() < 2.6 * w.size());
    let under =
        beside(slots, i, true, |w| within(w) && w.base() > r.y + 0.2 * w.size() && w.base() - r.y < 3.0 * w.size());
    let (a, above) = one_line(slots, &over)?;
    let (b, below) = one_line(slots, &under)?;
    // Both parts are centred on the bar, and the wider one is as wide.
    let em = above.size().max(below.size());
    let centred = |w: &Word| ((w.x0 + w.x1) - (r.x0 + r.x1)).abs() < 0.5 * em;
    let widest = (above.x1 - above.x0).max(below.x1 - below.x0);
    if !centred(&above) || !centred(&below) || r.x1 - r.x0 - widest > 0.6 * em || a.chars().count() > 160 {
        return None;
    }
    // The line the fraction stands on: words whose axis is the bar.
    let mut near: Option<(f64, f64, f64)> = None;
    let (first, last) = (over.first().copied().unwrap_or(i), under.last().copied().unwrap_or(i));
    let around = (0..first).rev().take(24).chain((last + 1)..(last + 25).min(slots.len()));
    for k in around {
        let Some(Ink::Word(w)) = &slots[k] else { continue };
        let gap = (w.x0 - r.x1).max(r.x0 - w.x1);
        if (w.base() - AXIS * w.size() - r.y).abs() < 0.12 * w.size()
            && gap < 8.0 * w.size()
            && gap > -0.5 * w.size()
            && w.size() > 0.95 * em
            && near.is_none_or(|n| gap < n.0)
        {
            near = Some((gap, w.base(), w.size()));
        }
    }
    let (base, size) = near.map_or((r.y + AXIS * em, em), |n| (n.1, n.2));
    let w = Word::on(r.x0, r.x1, base, size, format!("{}/{}", enclosed(&a), enclosed(&b)));
    let mut used = over;
    used.extend(under);
    Some((w, used))
}

/// Signs that TeX hangs from their top: big operators, tall delimiters.
fn hung(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| "∑∏∐∫∮⋀⋁⋂⋃⨁⨂⨀⨄⨆√()[]{}|‖⟨⟩⌊⌋⌈⌉".contains(c))
}

/// Two short lines in brackets with no bar between them: `C(n, k)`.
fn binomials(words: Vec<Word>) -> Vec<Word> {
    let mut out: Vec<Word> = Vec::with_capacity(words.len());
    let mut i = 0;
    while i < words.len() {
        let read = || -> Option<(Word, usize)> {
            let open = &words[i];
            let before = open.text.strip_suffix('(')?;
            let n = words[i + 1..].iter().take(12).position(|w| w.text.starts_with(')'))?;
            let (inner, close) = (&words[i + 1..i + 1 + n], &words[i + 1 + n]);
            let first = inner.first()?;
            // The upper line is set first; the lower one starts further down.
            let k = inner.iter().position(|w| w.base() - first.base() > 0.9 * first.size())?;
            let (up, down) = inner.split_at(k);
            let span =
                |ws: &[Word]| ws.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |r, w| (r.0.min(w.x0), r.1.max(w.x1)));
            let (a, b) = (span(up), span(down));
            let em = first.size();
            let low = down.iter().map(Word::base).fold(f64::NEG_INFINITY, f64::max);
            if ((a.0 + a.1) - (b.0 + b.1)).abs() > 0.5 * em
                || up.iter().any(|w| (w.base() - first.base()).abs() > 0.5 * em)
                || low - first.base() > 2.2 * em
                || a.0 < open.x1 - 0.3 * em
            {
                return None;
            }
            let text = format!(
                "{before}C({}, {}{}",
                render_line(&mut up.to_vec(), true),
                render_line(&mut down.to_vec(), true),
                close.text
            );
            // Its line is the one that runs between the two.
            let axis = (first.base() + low) / 2.0 - 0.35 * em;
            let around = i.checked_sub(1).and_then(|k| words.get(k)).into_iter().chain(words.get(i + n + 2));
            let line = around
                .filter(|w| (w.base() - AXIS * w.size() - axis).abs() < 0.4 * w.size())
                .max_by(|a, b| a.size().total_cmp(&b.size()));
            let (base, size) = line.map_or((axis + AXIS * open.size(), open.size()), |w| (w.base(), w.size()));
            Some((Word::on(open.x0, close.x1, base, size, text), n + 2))
        };
        match read() {
            Some((w, n)) => {
                out.push(w);
                i += n;
            }
            None => {
                out.push(words[i].clone());
                i += 1;
            }
        }
    }
    out
}

/// Puts hung signs on the line they are part of.
fn hang(mut words: Vec<Word>) -> Vec<Word> {
    // A tall bar is drawn as a stack of short ones.
    words.dedup_by(|b, a| {
        hung(&a.text) && a.text == b.text && (a.x0 - b.x0).abs() < 0.1 * a.size() && b.base() != a.base()
    });
    let place = |words: &[Word], i: usize| -> Option<f64> {
        let w = &words[i];
        let em = w.size();
        let level = |k: usize| -> Option<f64> {
            let v = words.get(k)?;
            let gap = (v.x0 - w.x1).max(w.x0 - v.x1);
            (!hung(&v.text) && v.size() > 0.85 * em && gap < 3.0 * em).then(|| v.base() - w.base())
        };
        let near: Vec<f64> = (i.saturating_sub(6)..i).rev().chain(i + 1..i + 7).filter_map(level).collect();
        if near.iter().any(|d| d.abs() < 0.12 * em) {
            return None;
        }
        // The nearest line whose axis runs through the sign.
        near.into_iter().find(|d| *d > 0.35 * em && *d < 2.0 * em)
    };
    let shifts: Vec<Option<f64>> =
        (0..words.len()).map(|i| if hung(&words[i].text) { place(&words, i) } else { None }).collect();
    for (w, d) in words.iter_mut().zip(shifts) {
        if let Some(d) = d {
            w.y0 += d;
            w.y1 += d;
        }
    }
    words
}

fn operator(s: &str) -> bool {
    s.chars().next_back().is_some_and(|c| "∑∏∐⋀⋁⋂⋃⨁⨂⨀⨄⨆𝔼".contains(c))
        || ["Pr", "E", "max", "min", "sup", "inf", "lim", "gcd", "Exp", "Var"].contains(&s)
}

/// The range set under (and over) a sum, a maximum or a probability is
/// written behind it, as a script.
fn limits(words: Vec<Word>) -> Vec<Word> {
    let mut out: Vec<Word> = Vec::with_capacity(words.len());
    let mut i = 0;
    while i < words.len() {
        let mut op = words[i].clone();
        i += 1;
        if !operator(&op.text) {
            out.push(op);
            continue;
        }
        let em = op.size();
        let script = |w: &Word| w.size() < 0.85 * em;
        let centred = |ws: &[Word]| {
            let x0 = ws.iter().map(|w| w.x0).fold(f64::INFINITY, f64::min);
            let x1 = ws.iter().map(|w| w.x1).fold(f64::NEG_INFINITY, f64::max);
            !ws.is_empty() && ((x0 + x1) - (op.x0 + op.x1)).abs() < 0.5 * em
        };
        // Set below: what comes next in small type, centred, further down
        // than an index would be.
        let n = words[i..].iter().take_while(|w| script(w) && w.base() - op.base() > 0.45 * em).count();
        let under = &words[i..i + n];
        // Set above: what came just before.
        let m = out.iter().rev().take_while(|w| script(w) && op.base() - w.base() > 0.6 * em).count();
        let over = &out[out.len() - m..];
        let mut text = op.text.clone();
        let put = |ws: &[Word], sign: char, text: &mut String| {
            if centred(ws) && ws.iter().all(|w| (w.base() - op.base()).abs() < 3.0 * em) {
                text.push(sign);
                text.push_str(&wrap(&render_line(&mut ws.to_vec(), true)));
                true
            } else {
                false
            }
        };
        let below = put(under, '_', &mut text);
        let above = put(over, '^', &mut text);
        if below {
            i += n;
        }
        if above {
            out.truncate(out.len() - m);
        }
        op.text = text;
        out.push(op);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(x0: f64, x1: f64, base: f64, size: f64, text: &str) -> Ink {
        Ink::Word(Word::on(x0, x1, base, size, text.into()))
    }

    fn line(inks: Vec<Ink>) -> String {
        render_line(&mut flatten(inks), true)
    }

    #[test]
    fn fractions_are_written_with_a_slash() {
        // Adv(A) ≤ q²/2ⁿ + ε, in a display.
        let r = Rule { x0: 60.0, x1: 72.0, y: 97.5 };
        let inks = vec![
            w(0.0, 30.0, 100.0, 10.0, "Adv(A)"),
            w(40.0, 48.0, 100.0, 10.0, "≤"),
            w(61.5, 66.5, 93.2, 10.0, "q"),
            w(66.5, 70.5, 89.6, 7.0, "2"),
            Ink::Rule(r),
            w(60.5, 65.5, 106.8, 10.0, "2"),
            w(65.5, 71.0, 103.9, 7.0, "n"),
            w(75.0, 83.0, 100.0, 10.0, "+"),
            w(85.0, 90.0, 100.0, 10.0, "ε"),
        ];
        assert_eq!(line(inks), "Adv(A) ≤ q^2/2^n + ε");
        // In the text, in small type: "at least 1/2 of".
        let r = Rule { x0: 40.0, x1: 44.0, y: 97.5 };
        let inks = vec![
            w(0.0, 37.0, 100.0, 10.0, "least"),
            w(40.0, 44.0, 96.1, 7.0, "1"),
            Ink::Rule(r),
            w(40.0, 44.0, 103.4, 7.0, "2"),
            w(47.0, 55.0, 100.0, 10.0, "of"),
        ];
        assert_eq!(line(inks), "least 1/2 of");
    }

    #[test]
    fn a_line_of_a_table_is_no_fraction() {
        let r = Rule { x0: 0.0, x1: 200.0, y: 97.5 };
        let inks = vec![
            w(6.0, 40.0, 93.0, 10.0, "Scheme"),
            w(120.0, 150.0, 93.0, 10.0, "Size"),
            Ink::Rule(r),
            w(6.0, 40.0, 107.0, 10.0, "Groth16"),
        ];
        assert_eq!(flatten(inks).len(), 3);
    }

    #[test]
    fn roots_and_sums() {
        let r = Rule { x0: 18.0, x1: 40.0, y: 91.0 };
        let inks = vec![
            w(10.0, 18.0, 91.2, 10.0, "√"),
            Ink::Rule(r),
            w(18.0, 25.0, 100.0, 10.0, "q"),
            w(27.0, 33.0, 100.0, 10.0, "+"),
            w(35.0, 40.0, 100.0, 10.0, "1"),
        ];
        assert_eq!(line(inks), "√(q + 1)");
        // A displayed sum hangs from its top; its range is under and over it.
        let inks = vec![
            w(2.0, 6.0, 83.8, 7.0, "n"),
            w(-3.2, 11.2, 90.5, 10.0, "∑"),
            w(-1.0, 9.0, 111.0, 7.0, "i=1"),
            w(13.0, 18.0, 100.0, 10.0, "x"),
            w(18.0, 21.0, 101.5, 7.0, "i"),
        ];
        assert_eq!(line(inks), "∑_{i=1}^n x_i");
        let inks = vec![
            w(0.0, 4.0, 91.0, 10.0, "("),
            w(5.0, 10.0, 96.0, 7.0, "n"),
            w(5.5, 9.5, 103.5, 7.0, "k"),
            w(11.0, 15.0, 91.0, 10.0, ")"),
            w(18.0, 40.0, 100.0, 10.0, "chains"),
        ];
        assert_eq!(line(inks), "C(n, k) chains");
        let inks =
            vec![w(5.0, 17.0, 100.0, 10.0, "Pr"), w(0.0, 22.0, 109.0, 7.0, "x←D"), w(23.0, 50.0, 100.0, 10.0, "[f(x)")];
        assert_eq!(line(inks), "Pr_{x←D} [f(x)");
    }
}
