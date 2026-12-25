//! LaTeX to readable plain text.
//!
//! The output is what a reader would say aloud: formatting is dropped,
//! references are replaced by what they point to ("Lemma 3"), citations by
//! their keys, and mathematics by a compact Unicode rendering (`2^{-λ}`,
//! `Adv ≤ q/2^n`). User macros are expanded.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};

use crate::lex::{Kind, Token, lex};

/// A user-defined macro.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Macro {
    pub params: u8,
    /// The default of the first parameter when it is optional.
    pub default: Option<String>,
    pub body: String,
}

/// What a label points to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabelText {
    /// "Lemma", "Section", "Figure"... (empty when unknown).
    pub word: String,
    pub number: String,
}

/// Lookup tables used while converting.
#[derive(Clone, Debug, Default)]
pub struct Context {
    pub macros: HashMap<String, Macro>,
    pub labels: HashMap<String, LabelText>,
}

/// Groups, arguments and macros within one another that are followed. What is
/// deeper is left as it is written.
const MAX_LEVEL: u16 = 100;
/// The characters macros may write in one conversion, besides sixteen for
/// each character of the source. A macro of macros of macros can stand for
/// more than fits anywhere.
const ALLOWANCE: usize = 1 << 16;

/// Where a conversion stands: how deep it is, which macros it is writing
/// out, and how much more they may write.
#[derive(Clone, Copy)]
struct At<'a> {
    level: u16,
    within: Option<(&'a str, &'a At<'a>)>,
    left: &'a Cell<usize>,
}

impl<'a> At<'a> {
    fn top(left: &'a Cell<usize>) -> At<'a> {
        At { level: 0, within: None, left }
    }

    /// One level further in, unless that is too deep.
    fn deeper(self) -> Option<At<'a>> {
        (self.level < MAX_LEVEL).then_some(At { level: self.level + 1, ..self })
    }

    /// Whether the macro may be written out here. One that stands for itself,
    /// as while it is being typed, never comes to an end; one that is used in
    /// its own argument, as in `\abs{\abs{x}}`, does.
    fn may_expand(&self, name: &str, ctx: &Context) -> bool {
        let mut outer = self.within;
        while let Some((x, at)) = outer {
            if x == name {
                return self.left.get() > 0 && !stands_for_itself(name, ctx);
            }
            outer = at.within;
        }
        self.left.get() > 0
    }
}

/// Whether a macro occurs in what it stands for, itself or through others.
fn stands_for_itself(name: &str, ctx: &Context) -> bool {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut open = vec![name];
    while let Some(m) = open.pop().and_then(|n| ctx.macros.get(n)) {
        for t in lex(&m.body) {
            let Kind::Cmd(x) = t.kind else { continue };
            let x = x.trim_end_matches('*');
            if x == name {
                return true;
            }
            if ctx.macros.contains_key(x) && seen.insert(x) {
                open.push(x);
            }
        }
    }
    false
}

/// What macros may write when `source` characters are converted.
fn allowance(source: usize) -> Cell<usize> {
    Cell::new(ALLOWANCE + 16 * source)
}

/// Index of the token closing the group opened at `open`, or the slice end.
pub fn matching_close(toks: &[Token<'_>], open: usize) -> usize {
    let mut depth = 0usize;
    for (k, t) in toks.iter().enumerate().skip(open) {
        match t.kind {
            Kind::Open => depth += 1,
            Kind::Close => {
                depth -= 1;
                if depth == 0 {
                    return k;
                }
            }
            _ => {}
        }
    }
    toks.len()
}

fn is_blank(t: &Token<'_>) -> bool {
    match t.kind {
        Kind::Text(s) => s.trim().is_empty(),
        Kind::Comment(_) => true,
        _ => false,
    }
}

/// Skips whitespace and comments.
pub fn skip_blank(toks: &[Token<'_>], mut i: usize) -> usize {
    while i < toks.len() && is_blank(&toks[i]) {
        i += 1;
    }
    i
}

/// A `{...}` group at `i` (after blanks): the token range of its contents
/// and the index after the closing brace.
pub fn read_group(toks: &[Token<'_>], i: usize) -> Option<(std::ops::Range<usize>, usize)> {
    let i = skip_blank(toks, i);
    if toks.get(i)?.kind != Kind::Open {
        return None;
    }
    let close = matching_close(toks, i);
    Some((i + 1..close, (close + 1).min(toks.len())))
}

/// A `[...]` optional argument at `i` (after blanks, on the same paragraph).
pub fn read_optional(toks: &[Token<'_>], i: usize) -> Option<(std::ops::Range<usize>, usize)> {
    let i = skip_blank(toks, i);
    if toks.get(i)?.kind != Kind::LBracket {
        return None;
    }
    let mut depth = 0usize;
    let mut k = i + 1;
    while k < toks.len() {
        match toks[k].kind {
            Kind::Open => depth += 1,
            Kind::Close => {
                if depth == 0 {
                    return None;
                }
                depth -= 1;
            }
            Kind::RBracket if depth == 0 => return Some((i + 1..k, k + 1)),
            Kind::Par => return None,
            _ => {}
        }
        k += 1;
    }
    None
}

/// One argument: a group, or a single token.
pub fn read_arg(toks: &[Token<'_>], i: usize) -> Option<(std::ops::Range<usize>, usize)> {
    let i = skip_blank(toks, i);
    match toks.get(i)?.kind {
        Kind::Open => read_group(toks, i),
        Kind::Close | Kind::Par => None,
        Kind::Text(_) => Some((i..i + 1, i + 1)),
        _ => Some((i..i + 1, i + 1)),
    }
}

/// The source text of a token range.
pub fn source<'a>(src: &'a str, toks: &[Token<'_>], r: &std::ops::Range<usize>) -> &'a str {
    if r.start >= r.end || r.start >= toks.len() {
        return "";
    }
    &src[toks[r.start].start..toks[r.end - 1].end]
}

/// Converts LaTeX source to plain text.
pub fn detex(src: &str, ctx: &Context) -> String {
    let toks = lex(src);
    detex_tokens(src, &toks, 0..toks.len(), ctx)
}

/// Converts the tokens `range` of `src`.
pub fn detex_tokens(src: &str, toks: &[Token<'_>], range: std::ops::Range<usize>, ctx: &Context) -> String {
    let mut out = String::with_capacity(64);
    let left = allowance(source(src, toks, &(range.start..range.end.min(toks.len()))).len());
    text_mode(src, toks, range, ctx, At::top(&left), &mut out);
    tidy(&settle(out))
}

/// Converts mathematics (the inside of `$...$`).
pub fn detex_math(src: &str, ctx: &Context) -> String {
    let toks = lex(src);
    let mut out = String::new();
    math_mode(src, &toks, 0..toks.len(), ctx, At::top(&allowance(src.len())), &mut out);
    tidy(&settle(out))
}

/// Text that may carry some LaTeX, the way titles, abstracts and comments on
/// the web do: formulas become Unicode with `^{…}` and `_{…}`, the usual text
/// commands give way to what they say, and the rest stays as it is. Unlike
/// [`detex`], nothing is taken for a comment, a parameter or an alignment.
pub fn readable(s: &str) -> String {
    readable_at(s, 0)
}

fn readable_at(s: &str, level: u16) -> String {
    if level > MAX_LEVEL || !s.contains(['\\', '$', '`']) {
        return s.to_string();
    }
    let ctx = Context::default();
    let mut out = String::with_capacity(s.len());
    let mut quoted = false;
    let mut rest = s;
    while let Some(at) = rest.find(['\\', '$', '`', '~']) {
        let (before, here) = rest.split_at(at);
        out.push_str(before);
        rest = if let Some((inner, after)) = formula(here) {
            out.push_str(&detex_math(inner, &ctx));
            after
        } else if let Some(after) = here.strip_prefix("``") {
            quoted = true;
            out.push('“');
            after
        } else if let Some(after) = here.strip_prefix('\\') {
            command(after, &ctx, level, &mut out)
        } else {
            let (sign, after) = here.split_at(1);
            // A tie between two words; before a number it means "about".
            let tie = sign == "~" && out.ends_with(|c: char| !c.is_whitespace()) && !after.starts_with(' ');
            out.push_str(if tie { " " } else { sign });
            after
        };
    }
    out.push_str(rest);
    if quoted { out.replace("''", "”") } else { out }
}

/// The inside of the formula `s` starts with, and what follows it. A dollar
/// sign that closes after a space or before a digit counts money.
fn formula(s: &str) -> Option<(&str, &str)> {
    for (open, close) in [("$$", "$$"), ("\\(", "\\)"), ("\\[", "\\]")] {
        if let Some(r) = s.strip_prefix(open) {
            let end = r.find(close)?;
            return Some((&r[..end], &r[end + close.len()..]));
        }
    }
    let r = s.strip_prefix('$')?;
    let end = r.match_indices('$').map(|(i, _)| i).find(|&i| !r[..i].ends_with('\\'))?;
    let (inner, after) = (&r[..end], &r[end + 1..]);
    let money = inner.starts_with(char::is_whitespace) != inner.ends_with(char::is_whitespace)
        || after.starts_with(|c: char| c.is_ascii_digit());
    (!money && !inner.contains("\n\n")).then_some((inner, after))
}

/// The inside of the braces `s` starts with, and what follows them.
fn braces(s: &str) -> Option<(&str, &str)> {
    let mut depth = 0usize;
    for (i, c) in s.char_indices() {
        match c {
            '{' => depth += 1,
            _ if depth == 0 => return None,
            '}' if depth == 1 => return Some((&s[1..i], &s[i + 1..])),
            '}' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// Writes what a command outside a formula says, and returns what follows
/// it; `s` starts after the backslash.
fn command<'a>(s: &'a str, ctx: &Context, level: u16, out: &mut String) -> &'a str {
    let end = s.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(s.len());
    let (name, after) = s.split_at(end);
    match s.chars().next() {
        Some(c @ ('%' | '&' | '_' | '#' | '$' | '{' | '}')) => {
            out.push(c);
            return &s[1..];
        }
        // An accent, on the letter that follows or on the one in braces.
        Some('\'' | '"' | '`' | '^' | '~') => {
            let letter = match braces(&s[1..]) {
                Some((inner, _)) => inner.len() + 2,
                None => s[1..].chars().next().map_or(0, char::len_utf8),
            };
            let (accented, after) = s.split_at(1 + letter);
            out.push_str(&detex(&format!("\\{accented}"), ctx));
            return after;
        }
        _ => {}
    }
    let says = name.starts_with("text") || matches!(name, "emph" | "underline" | "url" | "mbox");
    let font = name.starts_with("math") || name == "operatorname";
    if (says || font)
        && let Some((inner, rest)) = braces(after)
    {
        if says {
            out.push_str(&readable_at(inner, level + 1));
        } else {
            out.push_str(&detex_math(&format!("\\{name}{{{inner}}}"), ctx));
        }
        return rest;
    }
    match math_symbol(name) {
        Some(symbol) => out.push_str(symbol),
        None => {
            out.push('\\');
            out.push_str(name);
        }
    }
    after
}

/// Collapses whitespace and removes spaces before punctuation.
pub fn tidy(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut newlines = 0;
    let mut space = false;
    for ch in s.chars() {
        if ch == '\n' {
            newlines += 1;
            continue;
        }
        if ch.is_whitespace() {
            space = true;
            continue;
        }
        if newlines >= 2 {
            while out.ends_with(' ') {
                out.pop();
            }
            if !out.is_empty() {
                out.push_str("\n\n");
            }
        } else if (space || newlines == 1)
            && !out.is_empty()
            && !out.ends_with(['\n', ' ', '(', '['])
            && !matches!(ch, ',' | '.' | ';' | ':' | ')' | ']')
        {
            out.push(' ');
        }
        newlines = 0;
        space = false;
        out.push(ch);
    }
    out
}

/// Commands that take arguments which are not prose: (name, optional
/// arguments to skip, mandatory arguments to skip).
const SKIP_ARGS: &[(&str, u8)] = &[
    ("label", 1),
    ("index", 1),
    ("vspace", 1),
    ("vspace*", 1),
    ("hspace", 1),
    ("hspace*", 1),
    ("color", 1),
    ("pagestyle", 1),
    ("thispagestyle", 1),
    ("bibliographystyle", 1),
    ("bibliography", 1),
    ("addbibresource", 1),
    ("includegraphics", 1),
    ("input", 1),
    ("include", 1),
    ("setlength", 2),
    ("addtolength", 2),
    ("setcounter", 2),
    ("addtocounter", 2),
    ("definecolor", 3),
    ("hypersetup", 1),
    ("usepackage", 1),
    ("documentclass", 1),
    ("newtheorem", 2),
    ("newtheorem*", 2),
    ("theoremstyle", 1),
    ("numberwithin", 2),
    ("thanks", 1),
    ("footnote", 1),
    ("footnotetext", 1),
    ("inst", 1),
    ("orcidID", 1),
    ("email", 1),
    ("institute", 1),
    ("date", 1),
    ("keywords", 1),
    ("captionsetup", 1),
    ("tikzset", 1),
    ("pgfplotsset", 1),
    ("phantom", 1),
    ("vphantom", 1),
    ("hphantom", 1),
    ("rule", 2),
    ("nocite", 1),
    ("todo", 1),
    ("marginpar", 1),
    ("pcalgostyle", 0),
    ("tag", 1),
    ("qedhere", 0),
];

const CITE_CMDS: &[&str] = &[
    "cite",
    "citep",
    "citet",
    "citealp",
    "citealt",
    "citeauthor",
    "citeyear",
    "parencite",
    "textcite",
    "autocite",
    "footcite",
    "Cite",
    "Citep",
    "Citet",
    "Parencite",
    "Textcite",
    "Autocite",
    "supercite",
    "fullcite",
];

const REF_CMDS: &[&str] =
    &["ref", "eqref", "cref", "Cref", "autoref", "pageref", "nameref", "vref", "Vref", "thmref", "lemref", "secref"];

pub fn is_cite_command(name: &str) -> bool {
    CITE_CMDS.contains(&name.trim_end_matches('*'))
}

pub fn is_ref_command(name: &str) -> bool {
    REF_CMDS.contains(&name.trim_end_matches('*'))
}

const MATH_ENVS: &[&str] = &[
    "equation",
    "align",
    "gather",
    "multline",
    "eqnarray",
    "displaymath",
    "math",
    "flalign",
    "alignat",
    "split",
    "aligned",
    "gathered",
    "cases",
    "array",
    "matrix",
    "pmatrix",
    "bmatrix",
    "IEEEeqnarray",
    "dmath",
];

pub fn is_math_env(name: &str) -> bool {
    MATH_ENVS.contains(&name.trim_end_matches('*'))
}

fn is_accent(cmd: &str) -> bool {
    matches!(cmd, "'" | "`" | "^" | "\"" | "~" | "c" | "v" | "H" | "k" | "u" | "r" | "." | "=")
}

fn accent(cmd: &str, base: char) -> Option<char> {
    let table: &[(char, &str)] = match cmd {
        "'" => &[
            ('a', "á"),
            ('e', "é"),
            ('i', "í"),
            ('o', "ó"),
            ('u', "ú"),
            ('y', "ý"),
            ('c', "ć"),
            ('n', "ń"),
            ('s', "ś"),
            ('z', "ź"),
            ('A', "Á"),
            ('E', "É"),
            ('I', "Í"),
            ('O', "Ó"),
            ('U', "Ú"),
            ('S', "Ś"),
        ],
        "`" => &[('a', "à"), ('e', "è"), ('i', "ì"), ('o', "ò"), ('u', "ù"), ('A', "À"), ('E', "È")],
        "^" => &[('a', "â"), ('e', "ê"), ('i', "î"), ('o', "ô"), ('u', "û"), ('A', "Â"), ('E', "Ê")],
        "\"" => &[
            ('a', "ä"),
            ('e', "ë"),
            ('i', "ï"),
            ('o', "ö"),
            ('u', "ü"),
            ('y', "ÿ"),
            ('A', "Ä"),
            ('O', "Ö"),
            ('U', "Ü"),
        ],
        "~" => &[('a', "ã"), ('n', "ñ"), ('o', "õ"), ('A', "Ã"), ('N', "Ñ"), ('O', "Õ")],
        "c" => &[('c', "ç"), ('C', "Ç"), ('s', "ş"), ('S', "Ş"), ('t', "ţ")],
        "v" => &[
            ('s', "š"),
            ('c', "č"),
            ('z', "ž"),
            ('r', "ř"),
            ('e', "ě"),
            ('n', "ň"),
            ('S', "Š"),
            ('C', "Č"),
            ('Z', "Ž"),
            ('R', "Ř"),
        ],
        "H" => &[('o', "ő"), ('u', "ű"), ('O', "Ő"), ('U', "Ű")],
        "k" => &[('a', "ą"), ('e', "ę")],
        "u" => &[('a', "ă"), ('g', "ğ")],
        "r" => &[('a', "å"), ('A', "Å"), ('u', "ů")],
        "." => &[('z', "ż"), ('Z', "Ż"), ('e', "ė")],
        "=" => &[('a', "ā"), ('e', "ē"), ('i', "ī"), ('o', "ō"), ('u', "ū")],
        _ => return None,
    };
    table.iter().find(|(b, _)| *b == base).and_then(|(_, s)| s.chars().next())
}

fn text_symbol(name: &str) -> Option<&'static str> {
    Some(match name {
        "&" => "&",
        "%" => "%",
        "$" => "$",
        "#" => "#",
        "_" => "_",
        "{" => "{",
        "}" => "}",
        "\\" | "newline" | "linebreak" | "par" => "\n",
        "," | ";" | ":" | " " | "quad" | "qquad" | "enspace" | "thinspace" | "xspace" | "space" | "hfill"
        | "smallskip" | "medskip" | "bigskip" | "noindent" | "indent" | "nobreak" | "break" | "allowbreak" => " ",
        "!" | "-" | "/" | "@" | "relax" | "protect" | "centering" | "raggedright" | "sloppy" | "maketitle"
        | "tableofcontents" | "clearpage" | "newpage" | "pagebreak" | "appendix" | "bfseries" | "itshape"
        | "rmfamily" | "sffamily" | "ttfamily" | "scshape" | "normalfont" | "em" | "bf" | "it" | "rm" | "sc" | "tt"
        | "small" | "footnotesize" | "scriptsize" | "tiny" | "large" | "Large" | "LARGE" | "huge" | "Huge"
        | "normalsize" | "displaystyle" | "textstyle" | "limits" | "nolimits" | "left" | "right" | "big" | "Big"
        | "bigg" | "Bigg" | "bigl" | "bigr" | "Bigl" | "Bigr" | "biggl" | "biggr" | "middle" | "nonumber" | "notag"
        | "hline" | "toprule" | "midrule" | "bottomrule" | "frenchspacing" | "balance" | "qed" | "qedsymbol"
        | "strut" | "null" | "ignorespaces" | "unskip" | "boldmath" | "unboldmath" => "",
        "ldots" | "dots" | "cdots" | "dotsc" | "dotsb" | "dotsm" | "textellipsis" => "…",
        "S" => "§",
        "P" => "¶",
        "copyright" => "©",
        "LaTeX" => "LaTeX",
        "TeX" => "TeX",
        "textbackslash" | "backslash" => "\\",
        "ss" => "ß",
        "o" => "ø",
        "O" => "Ø",
        "aa" => "å",
        "AA" => "Å",
        "ae" => "æ",
        "AE" => "Æ",
        "oe" => "œ",
        "l" => "ł",
        "L" => "Ł",
        "i" => "ı",
        "textendash" => "–",
        "textemdash" => "—",
        "textquoteleft" => "‘",
        "textquoteright" => "’",
        "textquotedblleft" | "lq" => "“",
        "textquotedblright" | "rq" => "”",
        "textbar" => "|",
        "textless" => "<",
        "textgreater" => ">",
        "texttildelow" | "textasciitilde" | "sim" => "~",
        "textasciicircum" => "^",
        "dag" | "dagger" => "†",
        "ddag" | "ddagger" => "‡",
        "pounds" => "£",
        "euro" => "€",
        "checkmark" => "✓",
        "item" => "\n• ",
        _ => return None,
    })
}

/// Unicode for a math command, or `None`.
pub fn math_symbol(name: &str) -> Option<&'static str> {
    Some(match name {
        "alpha" => "α",
        "beta" => "β",
        "gamma" => "γ",
        "delta" => "δ",
        "epsilon" | "varepsilon" => "ε",
        "zeta" => "ζ",
        "eta" => "η",
        "theta" | "vartheta" => "θ",
        "iota" => "ι",
        "kappa" => "κ",
        "lambda" => "λ",
        "mu" => "μ",
        "nu" => "ν",
        "xi" => "ξ",
        "pi" | "varpi" => "π",
        "rho" | "varrho" => "ρ",
        "sigma" | "varsigma" => "σ",
        "tau" => "τ",
        "upsilon" => "υ",
        "phi" | "varphi" => "φ",
        "chi" => "χ",
        "psi" => "ψ",
        "omega" => "ω",
        "Gamma" => "Γ",
        "Delta" => "Δ",
        "Theta" => "Θ",
        "Lambda" => "Λ",
        "Xi" => "Ξ",
        "Pi" => "Π",
        "Sigma" => "Σ",
        "Upsilon" => "Υ",
        "Phi" => "Φ",
        "Psi" => "Ψ",
        "Omega" => "Ω",
        "leq" | "le" | "leqslant" => "≤",
        "geq" | "ge" | "geqslant" => "≥",
        "neq" | "ne" => "≠",
        "approx" => "≈",
        "equiv" => "≡",
        "sim" => "∼",
        "simeq" => "≃",
        "cong" => "≅",
        "propto" => "∝",
        "ll" => "≪",
        "gg" => "≫",
        "in" => "∈",
        "notin" => "∉",
        "ni" => "∋",
        "subseteq" => "⊆",
        "subset" => "⊂",
        "supseteq" => "⊇",
        "supset" => "⊃",
        "subsetneq" => "⊊",
        "cup" | "bigcup" => "∪",
        "cap" | "bigcap" => "∩",
        "setminus" => "∖",
        "emptyset" | "varnothing" => "∅",
        "times" => "×",
        "cdot" => "·",
        "div" => "÷",
        "pm" => "±",
        "mp" => "∓",
        "circ" => "∘",
        "ast" => "∗",
        "star" => "⋆",
        "oplus" | "bigoplus" | "xor" => "⊕",
        "otimes" | "bigotimes" => "⊗",
        "odot" => "⊙",
        "to" | "rightarrow" | "longrightarrow" => "→",
        "leftarrow" | "gets" | "longleftarrow" => "←",
        "leftrightarrow" => "↔",
        "Rightarrow" | "implies" | "Longrightarrow" => "⇒",
        "Leftarrow" | "impliedby" => "⇐",
        "Leftrightarrow" | "iff" | "Longleftrightarrow" => "⇔",
        "mapsto" => "↦",
        "hookrightarrow" => "↪",
        "twoheadrightarrow" => "↠",
        "uparrow" => "↑",
        "downarrow" => "↓",
        "forall" => "∀",
        "exists" => "∃",
        "nexists" => "∄",
        "neg" | "lnot" => "¬",
        "wedge" | "land" | "bigwedge" => "∧",
        "vee" | "lor" | "bigvee" => "∨",
        "bot" | "perp" => "⊥",
        "top" => "⊤",
        "vdash" => "⊢",
        "models" => "⊨",
        "infty" => "∞",
        "partial" => "∂",
        "nabla" => "∇",
        "sum" => "Σ",
        "prod" => "Π",
        "int" => "∫",
        "sqrt" => "√",
        "ell" => "ℓ",
        "hbar" => "ℏ",
        "aleph" => "ℵ",
        "langle" => "⟨",
        "rangle" => "⟩",
        "lceil" => "⌈",
        "rceil" => "⌉",
        "lfloor" => "⌊",
        "rfloor" => "⌋",
        "|" | "Vert" | "lVert" | "rVert" => "‖",
        "vert" | "mid" | "lvert" | "rvert" => "|",
        "parallel" => "∥",
        "angle" => "∠",
        "triangle" => "△",
        "triangleq" => "≜",
        "coloneqq" | "coloneq" => ":=",
        "eqqcolon" => "=:",
        "prime" => "′",
        "dots" | "ldots" | "cdots" | "dotsc" | "dotsb" | "vdots" | "ddots" => "…",
        "colon" => ":",
        "lbrace" | "{" => "{",
        "rbrace" | "}" => "}",
        "lbrack" => "[",
        "rbrack" => "]",
        "%" => "%",
        "&" => "&",
        "#" => "#",
        "_" => "_",
        "$" => "$",
        "getsr" | "sample" | "sampleset" | "rgets" | "getr" | "xleftarrow" => "←$",
        "bin" | "bits" => "{0,1}",
        "secpar" | "secparam" => "λ",
        "concat" => "‖",
        "S" => "§",
        _ => return None,
    })
}

fn blackboard(letter: &str) -> Option<&'static str> {
    Some(match letter {
        "A" => "𝔸",
        "C" => "ℂ",
        "E" => "𝔼",
        "F" => "𝔽",
        "G" => "𝔾",
        "H" => "ℍ",
        "K" => "𝕂",
        "N" => "ℕ",
        "P" => "ℙ",
        "Q" => "ℚ",
        "R" => "ℝ",
        "T" => "𝕋",
        "Z" => "ℤ",
        "1" => "𝟙",
        _ => return None,
    })
}

/// One-argument commands whose argument is kept (font changes, boxes).
fn keeps_argument(name: &str) -> bool {
    matches!(
        name.trim_end_matches('*'),
        "textbf"
            | "textit"
            | "emph"
            | "textsc"
            | "texttt"
            | "textrm"
            | "textsf"
            | "textsl"
            | "textmd"
            | "textup"
            | "textnormal"
            | "underline"
            | "uline"
            | "mbox"
            | "hbox"
            | "fbox"
            | "text"
            | "mathrm"
            | "mathsf"
            | "mathbf"
            | "mathit"
            | "mathtt"
            | "mathcal"
            | "mathscr"
            | "mathfrak"
            | "boldsymbol"
            | "bm"
            | "pmb"
            | "operatorname"
            | "mathnormal"
            | "textup*"
            | "ensuremath"
            | "caption"
            | "title"
            | "section"
            | "subsection"
            | "subsubsection"
            | "paragraph"
            | "subparagraph"
            | "chapter"
            | "part"
            | "overline"
            | "bar"
            | "hat"
            | "widehat"
            | "tilde"
            | "widetilde"
            | "vec"
            | "dot"
            | "ddot"
            | "mathstrut"
            | "textsuperscript"
            | "textsubscript"
            | "pcbox"
            | "boxed"
            | "smash"
            | "highlight"
            | "hl"
            | "ul"
            | "st"
            | "sout"
    )
}

fn expand_macro(src: &str, toks: &[Token<'_>], mut i: usize, m: &Macro) -> (String, usize) {
    let mut args: Vec<String> = Vec::with_capacity(m.params as usize);
    let mut k = 0;
    if m.params > 0
        && let Some(def) = &m.default
    {
        match read_optional(toks, i) {
            Some((r, next)) => {
                args.push(source(src, toks, &r).to_string());
                i = next;
            }
            None => args.push(def.clone()),
        }
        k = 1;
    }
    while k < m.params {
        match read_arg(toks, i) {
            Some((r, next)) => {
                args.push(source(src, toks, &r).to_string());
                i = next;
            }
            None => args.push(String::new()),
        }
        k += 1;
    }
    let mut body = String::with_capacity(m.body.len() + 16);
    let b = m.body.as_bytes();
    let mut p = 0;
    while p < b.len() {
        if b[p] == b'#' && p + 1 < b.len() && b[p + 1].is_ascii_digit() {
            let n = (b[p + 1] - b'0') as usize;
            if n >= 1 && n <= args.len() {
                body.push_str(&args[n - 1]);
            }
            p += 2;
        } else {
            let ch_len = m.body[p..].chars().next().map(char::len_utf8).unwrap_or(1);
            body.push_str(&m.body[p..p + ch_len]);
            p += ch_len;
        }
    }
    (body, i)
}

fn reference(name: &str, labels: &str, ctx: &Context, out: &mut String) {
    let name = name.trim_end_matches('*');
    let mut first = true;
    for l in labels.split(',').map(str::trim).filter(|l| !l.is_empty()) {
        if !first {
            out.push_str(", ");
        }
        first = false;
        match ctx.labels.get(l) {
            Some(t) => match name {
                "eqref" => {
                    out.push('(');
                    out.push_str(&t.number);
                    out.push(')');
                }
                "cref" | "Cref" | "autoref" | "vref" | "Vref" | "nameref" => {
                    if !t.word.is_empty() {
                        out.push_str(&t.word);
                        out.push(' ');
                    }
                    out.push_str(&t.number);
                }
                "thmref" => {
                    out.push_str("Theorem ");
                    out.push_str(&t.number);
                }
                "lemref" => {
                    out.push_str("Lemma ");
                    out.push_str(&t.number);
                }
                "secref" => {
                    out.push_str("Section ");
                    out.push_str(&t.number);
                }
                _ => out.push_str(&t.number),
            },
            None => out.push_str("??"),
        }
    }
}

/// Skips the end of a math region opened at `i` (the opening token) and
/// returns (content range, index after the closer).
fn math_region(toks: &[Token<'_>], i: usize, end: usize) -> (std::ops::Range<usize>, usize) {
    let closer: Kind<'_> = match toks[i].kind {
        Kind::Dollar => Kind::Dollar,
        Kind::DoubleDollar => Kind::DoubleDollar,
        Kind::Cmd("(") => Kind::Cmd(")"),
        _ => Kind::Cmd("]"),
    };
    let mut depth = 0usize;
    let mut k = i + 1;
    while k < end {
        match toks[k].kind {
            Kind::Open => depth += 1,
            Kind::Close => depth = depth.saturating_sub(1),
            // Inline mathematics does not cross a paragraph break.
            Kind::Par if closer == Kind::Dollar => return (i + 1..k, k),
            x if x == closer && depth == 0 => return (i + 1..k, k + 1),
            _ => {}
        }
        k += 1;
    }
    (i + 1..end, end)
}

/// The index of `\end{name}` matching a `\begin{name}` whose arguments end
/// at `from`.
pub fn env_end(toks: &[Token<'_>], from: usize, end: usize, name: &str) -> usize {
    let mut depth = 0usize;
    let mut k = from;
    while k < end {
        if let Kind::Cmd(c) = toks[k].kind
            && (c == "begin" || c == "end")
            && let Some((r, _)) = read_group(toks, k + 1)
            && r.len() == 1
            && let Kind::Text(n) = toks[r.start].kind
            && n == name
        {
            if c == "begin" {
                depth += 1;
            } else if depth == 0 {
                return k;
            } else {
                depth -= 1;
            }
        }
        k += 1;
    }
    end
}

fn text_mode(
    src: &str,
    toks: &[Token<'_>],
    range: std::ops::Range<usize>,
    ctx: &Context,
    at: At<'_>,
    out: &mut String,
) {
    let end = range.end.min(toks.len());
    let Some(at) = at.deeper() else { return out.push_str(source(src, toks, &(range.start..end))) };
    let mut i = range.start;
    while i < end {
        let t = toks[i];
        match t.kind {
            Kind::Text(s) => {
                // TeX skips the spaces after a control word: `\owf s`.
                let after_word = i > range.start
                    && matches!(toks[i - 1].kind, Kind::Cmd(n) if n.starts_with(|c: char| c.is_ascii_alphabetic()))
                    && toks[i - 1].end == t.start;
                push_text(if after_word { s.trim_start_matches([' ', '\t', '\n']) } else { s }, out);
                i += 1;
            }
            Kind::Comment(_) => i += 1,
            Kind::Verbatim(s) => {
                out.push_str(s);
                i += 1;
            }
            Kind::Par => {
                out.push_str("\n\n");
                i += 1;
            }
            Kind::Open | Kind::Close => i += 1,
            Kind::LBracket => {
                out.push('[');
                i += 1;
            }
            Kind::RBracket => {
                out.push(']');
                i += 1;
            }
            Kind::Dollar | Kind::DoubleDollar | Kind::Cmd("(") | Kind::Cmd("[") => {
                let (r, next) = math_region(toks, i, end);
                out.push(' ');
                math_mode(src, toks, r, ctx, at, out);
                out.push(' ');
                i = next;
            }
            Kind::Cmd(name) => i = text_command(src, toks, i, end, name, ctx, at, out),
        }
    }
}

fn push_text(s: &str, out: &mut String) {
    let mut rest = s;
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix("---") {
            out.push('—');
            rest = r;
        } else if let Some(r) = rest.strip_prefix("--") {
            out.push('–');
            rest = r;
        } else if let Some(r) = rest.strip_prefix("``") {
            out.push('“');
            rest = r;
        } else if let Some(r) = rest.strip_prefix("''") {
            out.push('”');
            rest = r;
        } else {
            let ch = rest.chars().next().unwrap_or(' ');
            out.push(match ch {
                '~' => ' ',
                '`' => '‘',
                c => c,
            });
            rest = &rest[ch.len_utf8()..];
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn text_command(
    src: &str,
    toks: &[Token<'_>],
    i: usize,
    end: usize,
    name: &str,
    ctx: &Context,
    at: At<'_>,
    out: &mut String,
) -> usize {
    let bare = name.trim_end_matches('*');
    if let Some(m) = ctx.macros.get(bare)
        && at.may_expand(bare, ctx)
    {
        let (body, next) = expand_macro(src, toks, i + 1, m);
        at.left.set(at.left.get().saturating_sub(body.len() + 1));
        let sub = lex(&body);
        text_mode(&body, &sub, 0..sub.len(), ctx, At { within: Some((bare, &at)), ..at }, out);
        return next;
    }
    if is_cite_command(name) {
        let mut k = i + 1;
        while let Some((_, next)) = read_optional(toks, k) {
            k = next;
        }
        if let Some((r, next)) = read_group(toks, k) {
            out.push('[');
            out.push_str(&source(src, toks, &r).split(',').map(str::trim).collect::<Vec<_>>().join(", "));
            out.push(']');
            return next;
        }
        return k;
    }
    if is_ref_command(name) {
        if let Some((r, next)) = read_group(toks, i + 1) {
            reference(name, source(src, toks, &r), ctx, out);
            return next;
        }
        return i + 1;
    }
    match bare {
        "begin" | "end" => {
            let Some((r, mut next)) = read_group(toks, i + 1) else { return i + 1 };
            let env = source(src, toks, &r);
            if bare == "begin" {
                if is_math_env(env) {
                    if (env.starts_with("alignat") || env.starts_with("array") || env.starts_with("IEEEeqnarray"))
                        && let Some((_, n2)) = read_group(toks, next)
                    {
                        next = n2;
                    }
                    let stop = env_end(toks, next, end, env);
                    out.push(' ');
                    math_mode(src, toks, next..stop, ctx, at, out);
                    out.push(' ');
                    return stop;
                }
                match env {
                    "tabular" | "tabular*" | "tabularx" | "longtable" | "minipage" | "thebibliography"
                    | "subfigure" | "wrapfigure" | "multicols" | "adjustbox" | "tcolorbox" => {
                        while let Some((_, n2)) = read_optional(toks, next) {
                            next = n2;
                        }
                        while let Some((_, n2)) = read_group(toks, next) {
                            next = n2;
                        }
                    }
                    "tikzpicture" | "pgfpicture" | "tikzcd" | "axis" | "comment" => {
                        return env_end(toks, next, end, env);
                    }
                    "figure" | "figure*" | "table" | "table*" | "algorithm" | "itemize" | "enumerate"
                    | "description" => {
                        if let Some((_, n2)) = read_optional(toks, next) {
                            next = n2;
                        }
                    }
                    _ => {}
                }
                out.push('\n');
            } else {
                out.push('\n');
            }
            next
        }
        "href" => {
            let Some((_, next)) = read_group(toks, i + 1) else { return i + 1 };
            next
        }
        "url" | "nolinkurl" | "path" | "doi" => {
            if let Some((r, next)) = read_group(toks, i + 1) {
                out.push_str(source(src, toks, &r));
                return next;
            }
            i + 1
        }
        "item" => {
            out.push_str("\n• ");
            if let Some((r, next)) = read_optional(toks, i + 1) {
                text_mode(src, toks, r, ctx, at, out);
                out.push(' ');
                return next;
            }
            i + 1
        }
        "frac" | "dfrac" | "tfrac" | "binom" | "sqrt" => math_command(src, toks, i, end, name, ctx, at, out),
        _ => {
            if let Some((_, n)) = SKIP_ARGS.iter().find(|(c, _)| *c == name) {
                let mut k = i + 1;
                while let Some((_, next)) = read_optional(toks, k) {
                    k = next;
                }
                for _ in 0..*n {
                    match read_group(toks, k) {
                        Some((_, next)) => k = next,
                        None => break,
                    }
                }
                return k;
            }
            // Accents: \'e, \"{o}, \c{c}, \v s.
            if is_accent(bare) {
                let symbol = !bare.starts_with(|c: char| c.is_ascii_alphabetic());
                let k = if symbol { i + 1 } else { skip_blank(toks, i + 1) };
                match toks.get(k).map(|t| t.kind) {
                    Some(Kind::Open) => {
                        let close = matching_close(toks, k);
                        let inner = source(src, toks, &(k + 1..close)).trim();
                        let letter = match inner {
                            "\\i" => Some('i'),
                            "\\j" => Some('j'),
                            other => other.chars().next(),
                        };
                        match letter {
                            Some(l) => out.push(accent(bare, l).unwrap_or(l)),
                            // `\^{}` and `\~{}` print the bare accent.
                            None if symbol => out.push_str(bare),
                            None => {}
                        }
                        return (close + 1).min(toks.len());
                    }
                    Some(Kind::Text(text)) => {
                        let lead = if symbol { 0 } else { text.len() - text.trim_start().len() };
                        if let Some(l) = text[lead..].chars().next().filter(|c| c.is_alphabetic()) {
                            out.push(accent(bare, l).unwrap_or(l));
                            push_text(&text[lead + l.len_utf8()..], out);
                            return k + 1;
                        }
                    }
                    Some(Kind::Cmd("i")) => {
                        out.push(accent(bare, 'i').unwrap_or('i'));
                        return k + 1;
                    }
                    _ => {}
                }
            }
            if let Some(s) = text_symbol(bare) {
                out.push_str(s);
                return i + 1;
            }
            if keeps_argument(bare) {
                let mut k = i + 1;
                if let Some((_, next)) = read_optional(toks, k) {
                    k = next;
                }
                if let Some((r, next)) = read_group(toks, k) {
                    text_mode(src, toks, r, ctx, at, out);
                    if matches!(bare, "section" | "subsection" | "subsubsection" | "chapter" | "caption" | "title") {
                        out.push_str(".\n\n");
                    } else if matches!(bare, "paragraph" | "subparagraph") {
                        out.push(' ');
                    }
                    return next;
                }
                return k;
            }
            if let Some(s) = math_symbol(bare) {
                out.push_str(s);
                return i + 1;
            }
            // Unknown: drop the name, keep what follows.
            i + 1
        }
    }
}

/// Mathematics is read one character at a time, so that `\frac12` and
/// `x^2y` take their arguments the way TeX does.
fn split_math<'a>(toks: &[Token<'a>]) -> Vec<Token<'a>> {
    let mut out = Vec::with_capacity(toks.len() * 2);
    for t in toks {
        let Kind::Text(s) = t.kind else {
            out.push(*t);
            continue;
        };
        let mut blank: Option<usize> = None;
        for (p, ch) in s.char_indices() {
            if ch.is_whitespace() {
                blank.get_or_insert(p);
                continue;
            }
            if let Some(b) = blank.take() {
                out.push(Token { kind: Kind::Text(&s[b..p]), start: t.start + b, end: t.start + p });
            }
            let e = p + ch.len_utf8();
            out.push(Token { kind: Kind::Text(&s[p..e]), start: t.start + p, end: t.start + e });
        }
        if let Some(b) = blank {
            out.push(Token { kind: Kind::Text(&s[b..]), start: t.start + b, end: t.end });
        }
    }
    out
}

fn math_mode(
    src: &str,
    toks: &[Token<'_>],
    range: std::ops::Range<usize>,
    ctx: &Context,
    at: At<'_>,
    out: &mut String,
) {
    let end = range.end.min(toks.len());
    if range.start >= end {
        return;
    }
    let fine = split_math(&toks[range.start..end]);
    math_fine(src, &fine, 0..fine.len(), ctx, at, out);
}

fn math_fine(
    src: &str,
    toks: &[Token<'_>],
    range: std::ops::Range<usize>,
    ctx: &Context,
    at: At<'_>,
    out: &mut String,
) {
    let end = range.end.min(toks.len());
    let Some(at) = at.deeper() else { return out.push_str(source(src, toks, &(range.start..end))) };
    let mut i = range.start;
    while i < end {
        let t = toks[i];
        match t.kind {
            Kind::Text(s) => {
                i += 1;
                match s.chars().next() {
                    None => {}
                    Some(c) if c.is_whitespace() => out.push(' '),
                    Some(c @ ('^' | '_')) => match read_arg(toks, i).filter(|(_, next)| *next <= end) {
                        Some((r, next)) => {
                            script(c, &math_arg(src, toks, r, ctx, at), out);
                            i = next;
                        }
                        None => out.push(c),
                    },
                    Some('&' | '~') => out.push(' '),
                    Some('\'') => out.push('′'),
                    Some(c) => out.push(c),
                }
            }
            Kind::Comment(_) => i += 1,
            Kind::Verbatim(s) => {
                out.push_str(s);
                i += 1;
            }
            Kind::Par => {
                out.push(' ');
                i += 1;
            }
            Kind::Open => {
                // A bare group: keep the contents.
                let close = matching_close(toks, i).min(end);
                math_fine(src, toks, i + 1..close, ctx, at, out);
                i = close + 1;
            }
            Kind::Close => i += 1,
            Kind::LBracket => {
                out.push('[');
                i += 1;
            }
            Kind::RBracket => {
                out.push(']');
                i += 1;
            }
            Kind::Dollar | Kind::DoubleDollar => i += 1,
            Kind::Cmd(name) => i = math_command(src, toks, i, end, name, ctx, at, out),
        }
    }
}

/// The text of one argument.
fn math_arg(src: &str, toks: &[Token<'_>], r: std::ops::Range<usize>, ctx: &Context, at: At<'_>) -> String {
    let mut inner = String::new();
    math_fine(src, toks, r, ctx, at, &mut inner);
    tidy(&settle(inner))
}

fn is_atom(s: &str) -> bool {
    s.chars().count() <= 1 || s.chars().all(|c| c.is_alphanumeric())
}

/// Stands after a script without braces until what follows it is known.
const SCRIPT_END: char = '\u{E000}';

/// Writes a script: letters and digits as they are, anything else in braces.
/// Primes are raised by themselves, and an empty script is none.
fn script(sign: char, inner: &str, out: &mut String) {
    if inner.is_empty() {
        return;
    }
    if sign == '^' && inner.chars().all(|c| c == '′') {
        out.push_str(inner);
        return;
    }
    out.push(sign);
    if inner == "*" {
        out.push('*');
    } else if inner.chars().all(char::is_alphanumeric) {
        out.push_str(inner);
        out.push(SCRIPT_END);
    } else {
        out.push('{');
        out.push_str(inner);
        out.push('}');
    }
}

/// Puts braces around the scripts that would run into what follows them:
/// `$n^2m$` is `n^{2}m`, and `$n^2 = m$` stays `n^2 = m`.
fn settle(s: String) -> String {
    if !s.contains(SCRIPT_END) {
        return s;
    }
    let mut out = String::with_capacity(s.len() + 8);
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c != SCRIPT_END {
            out.push(c);
        } else if chars.peek().is_some_and(|n| n.is_alphanumeric()) {
            let run: usize = out.chars().rev().take_while(|c| c.is_alphanumeric()).map(char::len_utf8).sum();
            out.insert(out.len() - run, '{');
            out.push('}');
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn math_command(
    src: &str,
    toks: &[Token<'_>],
    i: usize,
    end: usize,
    name: &str,
    ctx: &Context,
    at: At<'_>,
    out: &mut String,
) -> usize {
    let bare = name.trim_end_matches('*');
    if let Some(m) = ctx.macros.get(bare)
        && at.may_expand(bare, ctx)
    {
        let (body, next) = expand_macro(src, toks, i + 1, m);
        at.left.set(at.left.get().saturating_sub(body.len() + 1));
        let sub = lex(&body);
        math_mode(&body, &sub, 0..sub.len(), ctx, At { within: Some((bare, &at)), ..at }, out);
        return next;
    }
    // An argument in parentheses unless it is a single atom.
    let group = |k: usize, out: &mut String| -> usize {
        match read_arg(toks, k).filter(|(_, next)| *next <= end) {
            Some((r, next)) => {
                let inner = math_arg(src, toks, r, ctx, at);
                if is_atom(&inner) {
                    out.push_str(&inner);
                } else {
                    out.push('(');
                    out.push_str(&inner);
                    out.push(')');
                }
                next
            }
            None => k,
        }
    };
    let plain = |k: usize, out: &mut String| -> usize {
        match read_arg(toks, k).filter(|(_, next)| *next <= end) {
            Some((r, next)) => {
                math_fine(src, toks, r, ctx, at, out);
                next
            }
            None => k,
        }
    };
    match bare {
        "frac" | "dfrac" | "tfrac" | "nicefrac" | "cfrac" => {
            let k = group(i + 1, out);
            out.push('/');
            group(k, out)
        }
        "binom" | "tbinom" | "dbinom" => {
            out.push_str("C(");
            let k = plain(i + 1, out);
            out.push_str(", ");
            let k = plain(k, out);
            out.push(')');
            k
        }
        "sqrt" => {
            let mut k = i + 1;
            if let Some((_, next)) = read_optional(toks, k) {
                k = next;
            }
            out.push('√');
            group(k, out)
        }
        "mathbb" | "mathds" | "mathbbm" | "Bbb" => {
            if let Some((r, next)) = read_arg(toks, i + 1) {
                let s = source(src, toks, &r).trim();
                match blackboard(s) {
                    Some(b) => out.push_str(b),
                    None => out.push_str(s),
                }
                return next;
            }
            i + 1
        }
        "text" | "textrm" | "textsf" | "textit" | "textbf" | "texttt" | "textnormal" | "mbox" | "hbox"
        | "intertext" | "shortintertext" | "textsc" | "textup" => {
            if let Some((r, next)) = read_group(toks, i + 1) {
                // Back to prose, on the characters as written.
                let inner = source(src, toks, &r);
                let sub = lex(inner);
                out.push(' ');
                text_mode(inner, &sub, 0..sub.len(), ctx, at, out);
                out.push(' ');
                return next;
            }
            i + 1
        }
        "label" | "tag" | "phantom" | "vphantom" | "hphantom" | "vspace" | "hspace" | "color" => {
            read_group(toks, i + 1).map(|(_, next)| next).unwrap_or(i + 1)
        }
        "begin" | "end" => {
            let Some((r, mut next)) = read_group(toks, i + 1) else { return i + 1 };
            let env = source(src, toks, &r);
            if bare == "begin"
                && (env.starts_with("array") || env.starts_with("alignat") || env == "subarray")
                && let Some((_, n2)) = read_group(toks, next)
            {
                next = n2;
            }
            out.push(' ');
            next
        }
        "\\" | "cr" | "newline" => {
            // A row break, possibly with a length: \\[2pt].
            let mut k = i + 1;
            if let Some((_, next)) = read_optional(toks, k) {
                k = next;
            }
            out.push_str("; ");
            k
        }
        "," | ";" | ":" | " " | "quad" | "qquad" | "enspace" | "thinspace" | "medspace" | "thickspace" => {
            out.push(' ');
            i + 1
        }
        "not" => {
            out.push('¬');
            i + 1
        }
        "stackrel" | "overset" | "underset" => {
            // Keep the base; of the annotation only `$` (random sampling).
            let mut k = i + 1;
            let mut note = String::new();
            if let Some((r, next)) = read_arg(toks, k) {
                note = math_arg(src, toks, r, ctx, at);
                k = next;
            }
            let k = plain(k, out);
            if note.contains('$') {
                out.push('$');
            }
            k
        }
        "xleftarrow" | "xrightarrow" => {
            let mut k = i + 1;
            if let Some((_, next)) = read_optional(toks, k) {
                k = next;
            }
            let mut note = String::new();
            if let Some((r, next)) = read_arg(toks, k) {
                note = math_arg(src, toks, r, ctx, at);
                k = next;
            }
            out.push_str(if bare == "xleftarrow" { "←" } else { "→" });
            if note.contains('$') || note == "R" {
                out.push('$');
            }
            k
        }
        "left" | "right" | "big" | "Big" | "bigg" | "Bigg" | "bigl" | "bigr" | "Bigl" | "Bigr" | "biggl" | "biggr"
        | "middle" => {
            // `\left.` is an invisible delimiter.
            match toks.get(i + 1).map(|t| t.kind) {
                Some(Kind::Text(".")) => i + 2,
                _ => i + 1,
            }
        }
        _ => {
            if let Some(s) = math_symbol(bare) {
                out.push_str(s);
                return i + 1;
            }
            if keeps_argument(bare) {
                return plain(i + 1, out);
            }
            if let Some(s) = text_symbol(bare) {
                out.push_str(s.trim_matches('\n'));
                return i + 1;
            }
            // Operator-like names and unknown macros read as words:
            // \Pr, \log, \Adv, \Enc, \negl.
            if bare.chars().all(|c| c.is_ascii_alphabetic()) {
                if out.chars().next_back().is_some_and(char::is_alphanumeric) {
                    out.push(' ');
                }
                out.push_str(match bare {
                    "adv" | "advantage" => "Adv",
                    "prob" | "probsub" => "Pr",
                    "kgen" => "KGen",
                    "enc" => "Enc",
                    "dec" => "Dec",
                    "sig" => "Sig",
                    "verify" => "Vfy",
                    "expect" => "E",
                    other => other,
                });
                // A letter right after would run into the word: `\log n`.
                if let Some(Kind::Text(next)) = toks.get(skip_blank(toks, i + 1)).map(|t| t.kind)
                    && next.starts_with(|c: char| c.is_alphanumeric())
                {
                    out.push(' ');
                }
            }
            i + 1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> Context {
        let mut c = Context::default();
        c.macros.insert("owf".into(), Macro { params: 0, default: None, body: "one-way function".into() });
        c.macros.insert("Adv".into(), Macro { params: 2, default: None, body: "\\mathsf{Adv}^{#1}_{#2}".into() });
        c.macros.insert("G".into(), Macro { params: 1, default: Some("0".into()), body: "\\mathsf{G}_{#1}".into() });
        c.labels.insert("lem:a".into(), LabelText { word: "Lemma".into(), number: "3".into() });
        c.labels.insert("eq:b".into(), LabelText { word: "Equation".into(), number: "7".into() });
        c
    }

    #[test]
    fn prose() {
        let c = ctx();
        assert_eq!(
            detex(
                "If \\emph{\\owf s} exist, then --- by Lemma~\\ref{lem:a} and \\cref{lem:a} --- so do PRGs~\\cite{HILL99, GL89}.",
                &c
            ),
            "If one-way functions exist, then — by Lemma 3 and Lemma 3 — so do PRGs [HILL99, GL89]."
        );
        assert_eq!(
            detex("G\\\"odel, Erd\\H{o}s and H\\aa stad % a comment\nwrote\n\nNext.", &c),
            "Gödel, Erdős and Håstad wrote\n\nNext."
        );
        assert_eq!(detex("see \\eqref{eq:b}, \\ref{nope}", &c), "see (7), ??");
    }

    #[test]
    fn mathematics() {
        let c = ctx();
        assert_eq!(
            detex("$\\Adv{cpa}{\\Pi}(\\mathcal{A}) \\leq \\frac{q^2}{2^{\\lambda}} + \\negl(\\lambda)$", &c),
            "Adv^cpa_Π(A) ≤ (q^2)/(2^λ) + negl(λ)"
        );
        assert_eq!(detex("games $\\G$, $\\G[1]$ and $\\mathbb{Z}_p^*$", &c), "games G_0, G_1 and ℤ_p^*");
        assert_eq!(detex("\\[ x \\gets \\{0,1\\}^n \\]", &c), "x ← {0,1}^n");
        assert_eq!(detex("\\begin{align*} a &= b \\\\ c &\\le d \\end{align*}", &c), "a = b; c ≤ d");
        assert_eq!(detex("$\\Pr[b' = b] \\le \\tfrac12 + 2^{-128}$", &c), "Pr[b′ = b] ≤ 1/2 + 2^{-128}");
    }

    #[test]
    fn text_from_the_web() {
        for plain in ["No LaTeX: 100% of a_b, ~10x faster.", "It costs $5 and $6.", "From $20,000 to $30,000.", ""] {
            assert_eq!(readable(plain), plain);
        }
        assert_eq!(
            readable("Over $\\mathbb{F}_p$, 5\\% of the $O(n \\log n)$ work; proofs of $2^{17}$ bytes, a {set}."),
            "Over 𝔽_p, 5% of the O(n log n) work; proofs of 2^17 bytes, a {set}."
        );
        assert_eq!(
            readable("the \\emph{first} $ x $ in Section~3 of ``this'' paper"),
            "the first x in Section 3 of “this” paper"
        );
        assert_eq!(readable("\\(a \\le b\\) and \\textsf{Adv\\_A}, \\lambda bits"), "a ≤ b and Adv_A, λ bits");
        assert_eq!(readable("G\\\"odel, \\unknown{x}, a \\ b, $open"), "Gödel, \\unknown{x}, a \\ b, $open");
        assert_eq!(readable("one\n\ntwo $a$"), "one\n\ntwo a");
    }

    #[test]
    fn structure_is_dropped() {
        let c = ctx();
        let s = detex(
            "\\begin{itemize}\\item one \\item[b] two\\end{itemize}\\label{x}\\vspace{1em}text\\footnote{no}",
            &c,
        );
        assert_eq!(s, "• one • b two text");
        assert_eq!(detex("\\^{} and \\~{} and \\'{e}\\'a \\v{s} \\c c", &c), "^ and ~ and éá š ç");
        assert_eq!(
            detex("$\\frac12 + \\frac{a+b}{c} + \\sqrt2 + x^2y + \\log n$", &c),
            "1/2 + (a+b)/c + √2 + x^{2}y + log n"
        );
    }

    #[test]
    fn macros_come_to_an_end() {
        let mut c = Context::default();
        let mut define = |name: &str, params, body: &str| {
            c.macros.insert(name.into(), Macro { params, default: None, body: body.into() });
        };
        // One that stands for itself, directly or through another; one that
        // wraps the command it replaces; one used in its own argument.
        define("loop", 0, "\\loop\\loop\\loop");
        define("even", 0, "0\\odd\\odd");
        define("odd", 0, "1\\even\\even");
        define("section", 1, "New: \\section{#1}");
        define("abs", 1, "|#1|");
        // Forty that each stand for two of the next.
        for i in 0..40u8 {
            define(&format!("x{}", char::from(b'A' + i)), 0, &format!("\\x{0}\\x{0}", char::from(b'A' + i + 1)));
        }
        define("xi", 0, "x");
        let start = std::time::Instant::now();
        assert_eq!(detex("a \\loop b", &c), "a b");
        assert_eq!(detex("\\even", &c), "011");
        assert_eq!(detex("\\section{One}", &c), "New: One.");
        assert_eq!(detex("$\\abs{x + \\abs{y}}$", &c), "|x + |y||");
        detex("\\xA $\\xA$", &c);
        assert!(start.elapsed().as_secs() < 5);
    }

    #[test]
    fn nesting_has_a_limit() {
        let nested = |open: &str, close: &str| format!("{}a{}", open.repeat(20_000), close.repeat(20_000));
        let deep = [nested("{", "}"), nested("\\emph{", "}"), nested("$\\text{", "}$"), nested("\\frac{", "}")];
        std::thread::Builder::new()
            .stack_size(1 << 20)
            .spawn(move || {
                for s in deep {
                    detex(&s, &Context::default());
                    detex_math(&s, &Context::default());
                    assert!(readable(&s).contains('a'));
                }
            })
            .unwrap()
            .join()
            .unwrap();
        assert_eq!(readable("\\emph{a}} and \\textbf}"), "a} and \\textbf}");
    }

    #[test]
    fn scripts_end_where_they_end() {
        let c = ctx();
        let of = |s: &str| detex_math(s, &c);
        assert_eq!(of("n^2m + x_1y^{2n} \\le 2^\\lambda n"), "n^{2}m + x_{1}y^2n ≤ 2^λ n");
        assert_eq!(of("\\{0,1\\}^nm, \\Adv{hide}{}(A)"), "{0,1}^{n}m, Adv^hide(A)");
        assert_eq!(of("G^\\prime, f'', A^\\perp, x^{*}y, x^{a+b}"), "G′, f′′, A^{⊥}, x^*y, x^{a+b}");
        assert_eq!(of("\\G[1]x + \\G"), "G_{1}x + G_0");
    }
}
