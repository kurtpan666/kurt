//! The tokens of PDF content streams and character maps.
//!
//! Anything that is no token is skipped, so that a damaged stream loses a
//! word and not a page.

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Token<'a> {
    Number(f64),
    Name(Vec<u8>),
    Text(Vec<u8>),
    /// `[`, `]`, `<<` and `>>`.
    Open,
    Close,
    DictOpen,
    DictClose,
    Word(&'a [u8]),
}

pub(crate) struct Lexer<'a> {
    data: &'a [u8],
    at: usize,
}

fn blank(c: u8) -> bool {
    matches!(c, 0 | 9 | 10 | 12 | 13 | 32)
}

fn regular(c: u8) -> bool {
    !blank(c) && !b"()<>[]{}/%".contains(&c)
}

fn hex(c: u8) -> Option<u8> {
    (c as char).to_digit(16).map(|d| d as u8)
}

impl<'a> Lexer<'a> {
    pub(crate) fn new(data: &'a [u8]) -> Lexer<'a> {
        Lexer { data, at: 0 }
    }

    fn peek(&self) -> Option<u8> {
        self.data.get(self.at).copied()
    }

    fn run(&mut self, keep: impl Fn(u8) -> bool) -> &'a [u8] {
        let rest = self.data.get(self.at..).unwrap_or_default();
        let n = rest.iter().position(|&c| !keep(c)).unwrap_or(rest.len());
        self.at += n;
        &rest[..n]
    }

    /// Skips the data of an inline image, up to its `EI`.
    pub(crate) fn skip_image(&mut self) {
        let rest = self.data.get(self.at..).unwrap_or_default();
        let end = (1..rest.len().saturating_sub(2))
            .find(|&i| blank(rest[i]) && rest[i + 1..].starts_with(b"EI") && rest.get(i + 3).is_none_or(|&c| blank(c)));
        self.at += end.map_or(rest.len(), |i| i + 3);
    }

    fn name(&mut self) -> Vec<u8> {
        let raw = self.run(regular);
        let mut out = Vec::with_capacity(raw.len());
        let mut i = 0;
        while i < raw.len() {
            let code = (raw[i] == b'#').then(|| raw.get(i + 1..i + 3)).flatten();
            match code.and_then(|h| Some(hex(h[0])? << 4 | hex(h[1])?)) {
                Some(c) => {
                    out.push(c);
                    i += 3;
                }
                None => {
                    out.push(raw[i]);
                    i += 1;
                }
            }
        }
        out
    }

    /// A string in brackets, with its escapes undone.
    fn text(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut depth = 1;
        while let Some(c) = self.peek() {
            self.at += 1;
            match c {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                b'\\' => {
                    let Some(e) = self.peek() else { break };
                    self.at += 1;
                    match e {
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'b' => out.push(8),
                        b'f' => out.push(12),
                        b'0'..=b'7' => {
                            let mut v = u32::from(e - b'0');
                            for _ in 0..2 {
                                match self.peek() {
                                    Some(d @ b'0'..=b'7') => {
                                        v = v * 8 + u32::from(d - b'0');
                                        self.at += 1;
                                    }
                                    _ => break,
                                }
                            }
                            out.push(v as u8);
                        }
                        // A line broken in the file only.
                        b'\r' => {
                            if self.peek() == Some(b'\n') {
                                self.at += 1;
                            }
                        }
                        b'\n' => {}
                        e => out.push(e),
                    }
                    continue;
                }
                _ => {}
            }
            out.push(c);
        }
        out
    }
}

impl<'a> Iterator for Lexer<'a> {
    type Item = Token<'a>;

    fn next(&mut self) -> Option<Token<'a>> {
        loop {
            self.run(blank);
            let c = self.peek()?;
            if c == b'%' {
                self.run(|c| c != b'\n' && c != b'\r');
                continue;
            }
            if regular(c) {
                let w = self.run(regular);
                let number = c.is_ascii_digit() || b"+-.".contains(&c);
                // `--5` and `1.-2` have been seen.
                return Some(match std::str::from_utf8(w).ok().filter(|_| number) {
                    Some(s) => Token::Number(s.parse().unwrap_or_else(|_| {
                        let t: String = s.trim_start_matches('-').chars().take_while(|c| *c != '-').collect();
                        let v: f64 = t.parse().unwrap_or(0.0);
                        if s.starts_with('-') { -v } else { v }
                    })),
                    None => Token::Word(w),
                });
            }
            self.at += 1;
            let twice = self.peek() == Some(c);
            return Some(match c {
                b'/' => Token::Name(self.name()),
                b'(' => Token::Text(self.text()),
                b'[' => Token::Open,
                b']' => Token::Close,
                b'<' if twice => {
                    self.at += 1;
                    Token::DictOpen
                }
                b'>' if twice => {
                    self.at += 1;
                    Token::DictClose
                }
                b'<' => {
                    let digits: Vec<u8> = self.run(|c| c != b'>').iter().copied().filter_map(hex).collect();
                    self.at += 1;
                    Token::Text(digits.chunks(2).map(|d| d[0] << 4 | d.get(1).copied().unwrap_or(0)).collect())
                }
                _ => continue,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_is_read_token_by_token() {
        let t: Vec<Token<'_>> = Lexer::new(b"/F#31 9.96 Tf[(a\\(b\\)\\101)-28<66 6>]TJ % no\n<</A/B>>.5 w").collect();
        let name = |s: &str| Token::Name(s.into());
        assert_eq!(
            t,
            [
                name("F1"),
                Token::Number(9.96),
                Token::Word(b"Tf"),
                Token::Open,
                Token::Text(b"a(b)A".to_vec()),
                Token::Number(-28.0),
                Token::Text(vec![0x66, 0x60]),
                Token::Close,
                Token::Word(b"TJ"),
                Token::DictOpen,
                name("A"),
                name("B"),
                Token::DictClose,
                Token::Number(0.5),
                Token::Word(b"w"),
            ]
        );
    }

    #[test]
    fn images_and_damage_are_skipped() {
        let mut l = Lexer::new(b" \x01EI(\x02 EI Q");
        l.skip_image();
        assert_eq!(l.next(), Some(Token::Word(b"Q")));
        assert_eq!(
            Lexer::new(b"}{ --3 (open").collect::<Vec<_>>(),
            [Token::Number(-3.0), Token::Text(b"open".to_vec())]
        );
        assert_eq!(Lexer::new(b"<41").collect::<Vec<_>>(), [Token::Text(b"A".to_vec())]);
    }
}
