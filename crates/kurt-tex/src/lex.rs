//! A tolerant LaTeX tokenizer.
//!
//! It never fails: whatever the input, it yields tokens that cover it
//! exactly, so byte offsets map back to the source. Verbatim material is
//! kept opaque.

/// What a token is. Text slices borrow from the source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind<'a> {
    /// `\name` (letters and `@`) or `\x` for one other character; the name
    /// is stored without the backslash. A trailing `*` belongs to the name.
    Cmd(&'a str),
    Open,
    Close,
    LBracket,
    RBracket,
    /// `$`.
    Dollar,
    /// `$$`.
    DoubleDollar,
    /// `% ...` up to, not including, the line break.
    Comment(&'a str),
    /// The body of a verbatim-like environment or of `\verb`.
    Verbatim(&'a str),
    /// A blank line: a paragraph break.
    Par,
    /// Any other run of characters (including single line breaks).
    Text(&'a str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Token<'a> {
    pub kind: Kind<'a>,
    pub start: usize,
    pub end: usize,
}

/// Environments whose content is not LaTeX.
pub const VERBATIM_ENVS: [&str; 9] =
    ["verbatim", "verbatim*", "lstlisting", "minted", "comment", "Verbatim", "alltt", "filecontents", "filecontents*"];

fn is_letter(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'@'
}

/// Tokenizes `src`.
pub fn lex(src: &str) -> Vec<Token<'_>> {
    let b = src.as_bytes();
    let n = b.len();
    let mut out: Vec<Token<'_>> = Vec::with_capacity(n / 6 + 8);
    let mut i = 0;
    // Inside `$...$`, so that the `$$` of `$x$$y$` closes and reopens.
    let mut inline = false;
    while i < n {
        let start = i;
        match b[i] {
            b'\\' => {
                if i + 1 >= n {
                    i += 1;
                    out.push(Token { kind: Kind::Text(&src[start..i]), start, end: i });
                    continue;
                }
                if is_letter(b[i + 1]) {
                    let mut j = i + 1;
                    while j < n && is_letter(b[j]) {
                        j += 1;
                    }
                    if j < n && b[j] == b'*' {
                        j += 1;
                    }
                    let name = &src[i + 1..j];
                    i = j;
                    out.push(Token { kind: Kind::Cmd(name), start, end: i });
                    if name == "verb" || name == "verb*" {
                        // \verb<delim>...<delim>
                        if i < n && !b[i].is_ascii_whitespace() {
                            let delim = b[i];
                            let body = i + 1;
                            let mut j = body;
                            while j < n && b[j] != delim && b[j] != b'\n' {
                                j += 1;
                            }
                            out.push(Token { kind: Kind::Verbatim(&src[body..j]), start: i, end: (j + 1).min(n) });
                            i = (j + 1).min(n);
                        }
                    } else if name == "begin"
                        && let Some((env, after)) = brace_word(src, i)
                        && VERBATIM_ENVS.contains(&env)
                    {
                        // Emit `{env}` normally, then the raw body.
                        push_brace_word(&mut out, src, i, after);
                        let close = format!("\\end{{{env}}}");
                        let stop = src[after..].find(&close).map(|k| after + k).unwrap_or(n);
                        if stop > after {
                            out.push(Token { kind: Kind::Verbatim(&src[after..stop]), start: after, end: stop });
                        }
                        i = stop;
                    }
                } else {
                    // One non-letter character; it may be multi-byte.
                    let ch_len = src[i + 1..].chars().next().map(char::len_utf8).unwrap_or(1);
                    i += 1 + ch_len;
                    out.push(Token { kind: Kind::Cmd(&src[start + 1..i]), start, end: i });
                }
            }
            b'{' => {
                i += 1;
                out.push(Token { kind: Kind::Open, start, end: i });
            }
            b'}' => {
                i += 1;
                out.push(Token { kind: Kind::Close, start, end: i });
            }
            b'[' => {
                i += 1;
                out.push(Token { kind: Kind::LBracket, start, end: i });
            }
            b']' => {
                i += 1;
                out.push(Token { kind: Kind::RBracket, start, end: i });
            }
            b'$' => {
                if !inline && i + 1 < n && b[i + 1] == b'$' {
                    i += 2;
                    out.push(Token { kind: Kind::DoubleDollar, start, end: i });
                } else {
                    inline = !inline;
                    i += 1;
                    out.push(Token { kind: Kind::Dollar, start, end: i });
                }
            }
            b'%' => {
                let mut j = i;
                while j < n && b[j] != b'\n' {
                    j += 1;
                }
                out.push(Token { kind: Kind::Comment(&src[i..j]), start, end: j });
                // TeX also swallows the line break and the next line's indent.
                if j < n {
                    j += 1;
                    while j < n && (b[j] == b' ' || b[j] == b'\t') {
                        j += 1;
                    }
                }
                i = j;
                if i > out.last().map(|t| t.end).unwrap_or(0) {
                    // A hidden gap token keeps the stream contiguous.
                    let gap_start = out.last().map(|t| t.end).unwrap_or(0);
                    out.push(Token { kind: Kind::Comment(""), start: gap_start, end: i });
                }
                // The line after the comment is empty: still a paragraph break.
                if i < n && (b[i] == b'\n' || (b[i] == b'\r' && i + 1 < n && b[i + 1] == b'\n')) {
                    let mut k = i;
                    while k < n && b[k].is_ascii_whitespace() {
                        k += 1;
                    }
                    out.push(Token { kind: Kind::Par, start: i, end: k });
                    inline = false;
                    i = k;
                }
            }
            _ => {
                let mut j = i;
                let mut par_at: Option<usize> = None;
                while j < n {
                    match b[j] {
                        b'\\' | b'{' | b'}' | b'[' | b']' | b'$' | b'%' => break,
                        b'\n' => {
                            // A blank line?
                            let mut k = j + 1;
                            while k < n && (b[k] == b' ' || b[k] == b'\t' || b[k] == b'\r') {
                                k += 1;
                            }
                            if k < n && b[k] == b'\n' {
                                par_at = Some(j);
                                break;
                            }
                            j += 1;
                        }
                        _ => j += 1,
                    }
                }
                if let Some(p) = par_at {
                    if p > i {
                        out.push(Token { kind: Kind::Text(&src[i..p]), start: i, end: p });
                    }
                    let mut k = p;
                    while k < n && b[k].is_ascii_whitespace() {
                        k += 1;
                    }
                    out.push(Token { kind: Kind::Par, start: p, end: k });
                    inline = false;
                    i = k;
                } else {
                    out.push(Token { kind: Kind::Text(&src[i..j]), start: i, end: j });
                    i = j;
                }
            }
        }
    }
    out
}

/// The source without its comments, which are not for the readers of the
/// document.
pub fn without_comments(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let mut before = Kind::Par;
    // Inside of `\url{` a percent sign is one, and what it begins no comment.
    let (mut address, mut none) = (false, false);
    for t in lex(src) {
        let text = &src[t.start..t.end];
        // The line break after a comment comes as a comment without a text.
        none = address || (none && t.kind == Kind::Comment(""));
        match t.kind {
            Kind::Comment(_) if none => {
                out.push_str(text);
                address &= !text.contains('}');
            }
            Kind::Comment(_) => {
                // `\foo%` and `bar` on the next line are not `\foobar`.
                if matches!(before, Kind::Cmd(name) if name.ends_with(|c: char| c.is_ascii_alphabetic())) {
                    out.push(' ');
                }
            }
            // The comment before it took one of its line breaks.
            Kind::Par if text.matches('\n').count() < 2 => out.push_str("\n\n"),
            _ => out.push_str(text),
        }
        address = match (before, t.kind) {
            (Kind::Cmd("url" | "href" | "nolinkurl" | "path"), Kind::Open) => true,
            (_, Kind::Close | Kind::Par) => false,
            _ => address,
        };
        before = t.kind;
    }
    out
}

/// If `src[at..]` is `{word}` (optionally after spaces), returns the word and
/// the offset just past the closing brace.
fn brace_word(src: &str, at: usize) -> Option<(&str, usize)> {
    let rest = &src[at..];
    let trimmed = rest.trim_start_matches([' ', '\t']);
    let skip = rest.len() - trimmed.len();
    let inner = trimmed.strip_prefix('{')?;
    let close = inner.find('}')?;
    let word = &inner[..close];
    if word.contains(['{', '\\', '\n']) {
        return None;
    }
    Some((word, at + skip + 1 + close + 1))
}

fn push_brace_word<'a>(out: &mut Vec<Token<'a>>, src: &'a str, from: usize, after: usize) {
    let open = from + src[from..after].find('{').unwrap_or(0);
    if open > from {
        out.push(Token { kind: Kind::Text(&src[from..open]), start: from, end: open });
    }
    out.push(Token { kind: Kind::Open, start: open, end: open + 1 });
    if after - 1 > open + 1 {
        out.push(Token { kind: Kind::Text(&src[open + 1..after - 1]), start: open + 1, end: after - 1 });
    }
    out.push(Token { kind: Kind::Close, start: after - 1, end: after });
}

/// Line starts of a text, for mapping byte offsets to 1-based lines.
#[derive(Clone, Debug, Default)]
pub struct LineIndex {
    starts: Vec<usize>,
}

impl LineIndex {
    pub fn new(src: &str) -> LineIndex {
        let mut starts = vec![0];
        starts.extend(src.bytes().enumerate().filter(|(_, c)| *c == b'\n').map(|(i, _)| i + 1));
        LineIndex { starts }
    }

    /// The 1-based line of a byte offset.
    pub fn line(&self, offset: usize) -> u32 {
        match self.starts.binary_search(&offset) {
            Ok(i) => i as u32 + 1,
            Err(i) => i as u32,
        }
    }

    pub fn lines(&self) -> u32 {
        self.starts.len() as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(src: &str) -> Vec<Kind<'_>> {
        lex(src).into_iter().map(|t| t.kind).collect()
    }

    #[test]
    fn tokens_cover_the_source() {
        let src = "\\section*{A $x^2$ b} % note\n  text\\\\\n\nNext \\verb|a{b| and \\begin{verbatim}\n{raw\\\n\\end{verbatim} é\\'e";
        let toks = lex(src);
        let mut at = 0;
        for t in &toks {
            assert_eq!(t.start, at, "gap before {t:?}");
            assert!(t.end >= t.start);
            at = t.end;
        }
        assert_eq!(at, src.len());
    }

    #[test]
    fn comments_go_and_nothing_else_does() {
        assert_eq!(without_comments("a% one\n  b\n% a line\nc \\% d"), "ab\nc \\% d");
        assert_eq!(without_comments("\\foo% one\nbar"), "\\foo bar");
        assert_eq!(without_comments("a % one\n\nb"), "a \n\nb");
        assert_eq!(without_comments("\\url{http://a.b/c%20d} e % f\ng"), "\\url{http://a.b/c%20d} e % f\ng");
        assert_eq!(without_comments("\\url{http://a.b} e % f\ng"), "\\url{http://a.b} e g");
        assert_eq!(
            without_comments("\\verb|%| and\n\\begin{verbatim}\n% kept\n\\end{verbatim}"),
            "\\verb|%| and\n\\begin{verbatim}\n% kept\n\\end{verbatim}"
        );
    }

    #[test]
    fn commands_and_math() {
        assert_eq!(
            kinds("\\alpha$x$$$y$$\\[z\\]$a$$b$"),
            vec![
                Kind::Cmd("alpha"),
                Kind::Dollar,
                Kind::Text("x"),
                Kind::Dollar,
                Kind::DoubleDollar,
                Kind::Text("y"),
                Kind::DoubleDollar,
                Kind::Cmd("["),
                Kind::Text("z"),
                Kind::Cmd("]"),
                Kind::Dollar,
                Kind::Text("a"),
                Kind::Dollar,
                Kind::Dollar,
                Kind::Text("b"),
                Kind::Dollar,
            ]
        );
        assert_eq!(kinds("\\section*{A}")[0], Kind::Cmd("section*"));
    }

    #[test]
    fn verbatim_is_opaque() {
        let k = kinds("\\begin{verbatim}\n$ { \\x\n\\end{verbatim}");
        assert!(k.contains(&Kind::Verbatim("\n$ { \\x\n")));
        assert_eq!(k.last(), Some(&Kind::Close));
        let k = kinds("\\verb|{$|x");
        assert_eq!(k, vec![Kind::Cmd("verb"), Kind::Verbatim("{$"), Kind::Text("x")]);
    }

    #[test]
    fn paragraphs_and_lines() {
        let k = kinds("a\nb\n\n  c");
        assert_eq!(k, vec![Kind::Text("a\nb"), Kind::Par, Kind::Text("c")]);
        let li = LineIndex::new("a\nbc\n\nd");
        assert_eq!((li.line(0), li.line(2), li.line(3), li.line(6)), (1, 2, 2, 4));
        assert_eq!(li.lines(), 4);
    }
}
