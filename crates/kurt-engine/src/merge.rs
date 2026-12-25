//! Two changes to one text, put together. A document is often open in more
//! than one program, or in a folder that Git or another computer changes:
//! what was typed here and what was written there both count.

use serde::Serialize;

/// The most lines two versions may differ in before nobody wants them mixed.
const MOST: usize = 2000;

/// Whose lines count where both changed the same ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Mine,
    Theirs,
}

/// `mine` and `theirs` both come from `base`: the text with what changed in
/// either, or `None` when both changed the same lines and `clash` does not
/// say whose count. Lines that both put in at one place are all kept, theirs
/// first.
pub fn merge(base: &str, mine: &str, theirs: &str, clash: Option<Side>) -> Option<String> {
    if mine == theirs || theirs == base {
        return Some(mine.to_string());
    }
    if mine == base {
        return Some(theirs.to_string());
    }
    let ended = |s: &str| if s.is_empty() || s.ends_with('\n') { s.to_string() } else { format!("{s}\n") };
    let [base, mine_ended, theirs_ended] = [base, mine, theirs].map(ended);
    let lines = |s: &'_ str| s.split_inclusive('\n').map(String::from).collect::<Vec<_>>();
    let [b, m, t] = [&base, &mine_ended, &theirs_ended].map(|s| lines(s));
    let (Some(in_mine), Some(in_theirs)) = (kept(&b, &m), kept(&b, &t)) else {
        return clash.map(|side| if side == Side::Mine { mine } else { theirs }.to_string());
    };
    let mut out = String::with_capacity(mine.len().max(theirs.len()) + 64);
    let (mut i, mut j, mut k) = (0, 0, 0);
    loop {
        // Up to the next line that both have kept.
        let next = (i..b.len()).find_map(|p| Some((p, in_mine[p]?, in_theirs[p]?)));
        let (p, q, r) = next.unwrap_or((b.len(), m.len(), t.len()));
        let (was, now, other) = (&b[i..p], &m[j..q], &t[k..r]);
        if now == was {
            out.extend(other.iter().map(String::as_str));
        } else if other == was || other == now {
            out.extend(now.iter().map(String::as_str));
        } else if was.is_empty() {
            out.extend(other.iter().chain(now).map(String::as_str));
        } else {
            out.extend(if clash? == Side::Mine { now } else { other }.iter().map(String::as_str));
        }
        if next.is_none() {
            break;
        }
        out.push_str(&b[p]);
        (i, j, k) = (p + 1, q + 1, r + 1);
    }
    if !mine.ends_with('\n') && !theirs.ends_with('\n') {
        out.pop();
    }
    Some(out)
}

/// A change to a text: `length` UTF-16 units from `at` on give way to `text`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Edit {
    pub at: usize,
    pub length: usize,
    pub text: String,
}

/// What makes `to` of `from`, line by line, in order and with the places in
/// `from`: an editor that makes these changes keeps its cursor.
pub fn edits(from: &str, to: &str) -> Vec<Edit> {
    let lines = |s: &str| s.split_inclusive('\n').map(String::from).collect::<Vec<_>>();
    let (a, b) = (lines(from), lines(to));
    let stays = kept(&a, &b).unwrap_or_else(|| vec![None; a.len()]);
    let mut out = Vec::new();
    let mut next = 0;
    let mut change = Edit { at: 0, length: 0, text: String::new() };
    // After the last line comes the end of both.
    let end = (Some(b.len()), "");
    for (same, line) in stays.into_iter().zip(a.iter().map(String::as_str)).chain([end]) {
        let units = line.encode_utf16().count();
        let Some(j) = same else {
            change.length += units;
            continue;
        };
        change.text = b[next..j].concat();
        let after = change.at + change.length + units;
        if change.length > 0 || !change.text.is_empty() {
            out.push(change);
        }
        change = Edit { at: after, length: 0, text: String::new() };
        next = j + 1;
    }
    out
}

/// For each line of `a`, the line of `b` that it became, when it was kept;
/// `None` when the two have little in common. (Myers, "An O(ND) Difference
/// Algorithm and Its Variations", 1986.)
fn kept(a: &[String], b: &[String]) -> Option<Vec<Option<usize>>> {
    let head = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(x, y)| x == y).count();
    let mut out: Vec<Option<usize>> = (0..a.len()).map(|i| (i < head).then_some(i)).collect();
    for i in 1..=tail {
        out[a.len() - i] = Some(b.len() - i);
    }
    let (a, b) = (&a[head..a.len() - tail], &b[head..b.len() - tail]);
    // `reach[k]` is how far into `a` the diagonal `k` gets with so many
    // changes; the rounds are kept to find the way back.
    let (n, m) = (a.len() as isize, b.len() as isize);
    let most = (a.len() + b.len()).min(MOST) as isize;
    let at = |k: isize| (k + most + 1) as usize;
    let mut reach = vec![0isize; 2 * most as usize + 3];
    let mut rounds: Vec<Vec<isize>> = Vec::new();
    let down = |reach: &[isize], k: isize, d: isize| k == -d || (k != d && reach[at(k - 1)] < reach[at(k + 1)]);
    let last = 'found: {
        for d in 0..=most {
            rounds.push(reach[at(-d - 1)..=at(d + 1)].to_vec());
            for k in (-d..=d).step_by(2) {
                let mut x = if down(&reach, k, d) { reach[at(k + 1)] } else { reach[at(k - 1)] + 1 };
                while x < n && x - k < m && a[x as usize] == b[(x - k) as usize] {
                    x += 1;
                }
                reach[at(k)] = x;
                if x >= n && x - k >= m {
                    break 'found Some(d);
                }
            }
        }
        None
    }?;
    let (mut x, mut y) = (n, m);
    for d in (0..=last).rev() {
        let round = &rounds[d as usize];
        let was = |k: isize| round[(k + d + 1) as usize];
        let k = x - y;
        let from = if k == -d || (k != d && was(k - 1) < was(k + 1)) { k + 1 } else { k - 1 };
        let (px, py) = if d == 0 { (0, 0) } else { (was(from), was(from) - from) };
        while x > px && y > py {
            (x, y) = (x - 1, y - 1);
            out[head + x as usize] = Some(head + y as usize);
        }
        (x, y) = (px, py);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn merge(base: &str, mine: &str, theirs: &str) -> Option<String> {
        super::merge(base, mine, theirs, None)
    }

    /// Makes the changes the way an editor does.
    fn made(edits: &[Edit], text: &str) -> String {
        let mut units: Vec<u16> = text.encode_utf16().collect();
        for e in edits.iter().rev() {
            units.splice(e.at..e.at + e.length, e.text.encode_utf16());
        }
        String::from_utf16(&units).unwrap()
    }

    #[test]
    fn changes_in_different_places_go_together() {
        let base = "\\section{One}\nText.\n\n\\section{Two}\nMore.\n";
        let mine = "\\section{One}\nMy text.\n\n\\section{Two}\nMore.\n";
        let theirs = "\\section{One}\nText.\n\n\\section{Two}\nMore, and a claim.\n\n\\section{Three}\n";
        let both = "\\section{One}\nMy text.\n\n\\section{Two}\nMore, and a claim.\n\n\\section{Three}\n";
        assert_eq!(merge(base, mine, theirs).as_deref(), Some(both));
        assert_eq!(merge(base, theirs, mine).as_deref(), Some(both));
        assert_eq!(merge(base, mine, base).as_deref(), Some(mine));
        assert_eq!(merge(base, base, theirs).as_deref(), Some(theirs));
        assert_eq!(merge(base, mine, mine).as_deref(), Some(mine));
        // The same line, changed in two ways.
        assert_eq!(merge(base, mine, &base.replace("Text.", "Their text.")), None);
        // Entries that both add at the end of a bibliography.
        assert_eq!(merge("@a\n", "@a\n@mine", "@a\n@theirs\n").as_deref(), Some("@a\n@theirs\n@mine\n"));
        assert_eq!(merge("@a", "@a\n@mine", "@a\n@theirs").as_deref(), Some("@a\n@theirs\n@mine"));
        assert_eq!(merge("", "mine", "theirs").as_deref(), Some("theirs\nmine"));
        // Lines next to each other are read as one passage.
        assert_eq!(merge("gone\n", "", "gone\nnew\n"), None);
        // One was rewritten.
        let many = |w: &str| (0..3000).map(|i| format!("{w} {i}\n")).collect::<String>();
        let (old, new, longer) = (many("a"), many("b"), many("a") + "end\n");
        assert_eq!(merge(&old, &new, &longer), None);
        assert_eq!(super::merge(&old, &new, &longer, Some(Side::Theirs)), Some(longer));
        assert_eq!(edits(&old, &new), [Edit { at: 0, length: old.len(), text: new }]);
    }

    /// Where both changed the same line one side counts, elsewhere both do.
    #[test]
    fn a_choice_settles_only_what_clashes() {
        let (base, mine, theirs) = ("a\nb\nc\nd\ne\n", "a\nB1\nc\nd\ne\nf\n", "z\na\nB2\nc\ne\n");
        assert_eq!(merge(base, mine, theirs), None);
        let settled = |side| super::merge(base, mine, theirs, Some(side));
        assert_eq!(settled(Side::Mine).as_deref(), Some("z\na\nB1\nc\ne\nf\n"));
        assert_eq!(settled(Side::Theirs).as_deref(), Some("z\na\nB2\nc\ne\nf\n"));
    }

    #[test]
    fn an_editor_changes_only_the_lines_that_differ() {
        let e = |at, length, text: &str| Edit { at, length, text: text.into() };
        assert_eq!(edits("𝔽é\nb\nc\n", "𝔽é\nnew\nb\nC\nd"), [e(4, 0, "new\n"), e(6, 2, "C\nd")]);
        assert_eq!(edits("a\nb\nc", "c"), [e(0, 4, "")]);
        assert_eq!(edits("a", "a\n"), [e(0, 1, "a\n")]);
        assert_eq!(edits("", "x"), [e(0, 0, "x")]);
        assert_eq!(edits("same\n", "same\n"), []);
    }

    /// Nothing that was added is lost, and nothing that was removed on one
    /// side comes back.
    #[test]
    fn nothing_is_lost() {
        let mut state = 11u32;
        let mut roll = move |n: usize| {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (state >> 16) as usize % n
        };
        let mut merged = 0;
        for round in 0..3000 {
            // In every other round many lines are alike.
            let alike = round % 2 == 0;
            let base: Vec<String> =
                (0..roll(14)).map(|i| format!("line {}\n", if alike { roll(6) } else { i })).collect();
            let mut edit = |who: &str| {
                let mut v = base.clone();
                for i in 0..1 + roll(2) {
                    let at = roll(v.len() + 1);
                    match roll(3) {
                        0 if at < v.len() => drop(v.remove(at)),
                        1 if at < v.len() => v[at] = format!("{who} {round} {i}\n"),
                        _ => v.insert(at, format!("{who} {round} {i} new\n")),
                    }
                }
                v
            };
            let (mine, theirs) = (edit("mine"), edit("theirs"));
            let (b, m, t) = (base.concat(), mine.concat(), theirs.concat());
            let count = |v: &[String], l: &str| v.iter().filter(|x| *x == l).count() as isize;
            assert_eq!((made(&edits(&b, &m), &b), made(&edits(&m, &t), &m)), (m.clone(), t.clone()));
            let Some(both) = merge(&b, &m, &t) else { continue };
            merged += 1;
            let both: Vec<String> = both.split_inclusive('\n').map(String::from).collect();
            for l in both.iter().chain(&mine).chain(&theirs).chain(&base) {
                let [was, mine, theirs, now] = [&base, &mine, &theirs, &both].map(|v| count(v, l));
                let gone = [was - mine, was - theirs];
                let fits = if !l.starts_with("line") {
                    now == 1
                } else if alike {
                    // Both may have removed the same one of several.
                    (was - gone[0] - gone[1]..=mine.min(theirs)).contains(&now)
                } else {
                    now == mine.min(theirs)
                };
                assert!(fits, "{l:?}: {b:?} {m:?} {t:?} {both:?}");
            }
        }
        assert!(merged > 1500, "{merged}");
    }
}
