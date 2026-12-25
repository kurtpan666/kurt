//! Reads the content of a page: what it draws, and where.
//!
//! Only what bears text matters: glyphs, and the straight lines that belong
//! to formulas. Whatever is missing or damaged in a file is passed over.

use std::collections::HashMap;
use std::rc::Rc;

use lopdf::{Dictionary, Document, Object, ObjectId, Stream};

use crate::font::{Font, lookup, number, resolve};
use crate::glyphs::Sheet;
use crate::lexer::{Lexer, Token};

/// An affine map: `x' = a·x + c·y + e` and `y' = b·x + d·y + f`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Matrix(pub(crate) [f64; 6]);

impl Matrix {
    const ONE: Matrix = Matrix([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    fn shift(x: f64, y: f64) -> Matrix {
        Matrix([1.0, 0.0, 0.0, 1.0, x, y])
    }
    /// This map, and the next one after it.
    fn then(&self, next: &Matrix) -> Matrix {
        let (Matrix([a, b, c, d, e, f]), Matrix([p, q, r, s, t, u])) = (self, next);
        Matrix([a * p + b * r, a * q + b * s, c * p + d * r, c * q + d * s, e * p + f * r + t, e * q + f * s + u])
    }
    fn at(&self, (x, y): (f64, f64)) -> (f64, f64) {
        let Matrix([a, b, c, d, e, f]) = self;
        (a * x + c * y + e, b * x + d * y + f)
    }
    fn read(numbers: &[f64]) -> Option<Matrix> {
        numbers.first_chunk::<6>().map(|m| Matrix(*m))
    }
}

#[derive(Clone)]
struct State {
    ctm: Matrix,
    font: Option<Rc<Font>>,
    size: f64,
    /// Space added after each glyph, and after each blank.
    spacing: f64,
    word: f64,
    stretch: f64,
    leading: f64,
    rise: f64,
    /// Text that is there to be found, not seen.
    hidden: bool,
}

/// Straight lines and boxes, in the coordinates of the page.
#[derive(Default)]
struct Path {
    lines: Vec<((f64, f64), (f64, f64))>,
    boxes: Vec<((f64, f64), (f64, f64))>,
    start: Option<(f64, f64)>,
    at: Option<(f64, f64)>,
    curved: bool,
}

impl Path {
    fn line(&mut self, to: (f64, f64)) {
        if let Some(from) = self.at.replace(to) {
            self.lines.push((from, to));
        }
    }
    /// The one box that four sides make, if that is all there is.
    fn sides(&self) -> Option<((f64, f64), (f64, f64))> {
        let level = |(p, q): &((f64, f64), (f64, f64))| (p.0 - q.0).abs() < 0.01 || (p.1 - q.1).abs() < 0.01;
        let simple = !self.curved && self.boxes.is_empty() && (3..=5).contains(&self.lines.len());
        (simple && self.lines.iter().all(level)).then(|| (self.lines[0].0, self.lines[1].1))
    }
}

/// Forms may contain forms; this deep they are not text any more.
const DEEP: usize = 12;
/// Tokens read for one page at most.
const LONG: usize = 8_000_000;

pub(crate) struct Reader<'a> {
    doc: &'a Document,
    fonts: HashMap<ObjectId, Rc<Font>>,
    sheet: Sheet,
    left: usize,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(doc: &'a Document) -> Reader<'a> {
        Reader { doc, fonts: HashMap::new(), sheet: Sheet::default(), left: 0 }
    }

    /// An entry of a page, or of the group of pages it is in.
    fn inherited(&self, page: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
        let mut d = page;
        for _ in 0..64 {
            if let Some(o) = lookup(self.doc, d, key) {
                return Some(o);
            }
            d = lookup(self.doc, d, b"Parent")?.as_dict().ok()?;
        }
        None
    }

    fn numbers(&self, o: &Object) -> Vec<f64> {
        let list = o.as_array().into_iter().flatten();
        list.filter_map(|o| number(resolve(self.doc, o))).collect()
    }

    /// Everything a page draws.
    pub(crate) fn page(&mut self, id: ObjectId) -> Sheet {
        self.sheet = Sheet::default();
        self.left = LONG;
        let Ok(page) = self.doc.get_dictionary(id) else { return std::mem::take(&mut self.sheet) };
        if let Some([x0, y0, x1, y1]) =
            self.inherited(page, b"MediaBox").map(|m| self.numbers(m)).as_deref().and_then(|m| m.first_chunk::<4>())
            && (x1 - x0).abs() > 1.0
            && (y1 - y0).abs() > 1.0
        {
            self.sheet.media = [x0.min(*x1), y0.min(*y1), x0.max(*x1), y0.max(*y1)];
        }
        let mut content = Vec::new();
        let mut add = |o: &Object| {
            if let Some(s) = resolve(self.doc, o).as_stream().ok().and_then(|s| s.get_plain_content().ok()) {
                content.extend(s);
                content.push(b'\n');
            }
        };
        match lookup(self.doc, page, b"Contents") {
            Some(Object::Array(parts)) => parts.iter().for_each(&mut add),
            Some(o) => add(o),
            None => {}
        }
        let resources = self.inherited(page, b"Resources").and_then(|o| o.as_dict().ok());
        let state = State {
            ctm: Matrix::ONE,
            font: None,
            size: 0.0,
            spacing: 0.0,
            word: 0.0,
            stretch: 1.0,
            leading: 0.0,
            rise: 0.0,
            hidden: false,
        };
        self.run(&content, resources, state, 0);
        std::mem::take(&mut self.sheet)
    }

    /// What a name in the content of a page or form stands for.
    fn resource(&self, resources: Option<&'a Dictionary>, kind: &[u8], name: &[u8]) -> Option<&'a Object> {
        lookup(self.doc, resources?, kind)?.as_dict().ok()?.get(name).ok()
    }

    fn font(&mut self, resources: Option<&'a Dictionary>, name: &[u8]) -> Option<Rc<Font>> {
        let entry = self.resource(resources, b"Font", name)?;
        let id = entry.as_reference().ok();
        if let Some(f) = id.and_then(|id| self.fonts.get(&id)) {
            return Some(f.clone());
        }
        let mut font = Font::read(self.doc, resolve(self.doc, entry).as_dict().ok()?);
        if font.name.is_empty() {
            // Any name does that tells it from the others.
            font.name = id.map_or_else(|| String::from_utf8_lossy(name).into(), |id| id.0.to_string().into());
        }
        let font = Rc::new(font);
        if let Some(id) = id {
            self.fonts.insert(id, font.clone());
        }
        Some(font)
    }

    /// The text that a marked span says it stands for.
    fn reads_as(&self, args: &[Token<'_>], resources: Option<&'a Dictionary>) -> Option<String> {
        let raw = match args {
            [_, Token::Name(name)] => {
                let d = resolve(self.doc, self.resource(resources, b"Properties", name)?).as_dict().ok()?;
                lookup(self.doc, d, b"ActualText")?.as_str().ok()?.to_vec()
            }
            _ => {
                let at = args.iter().position(|a| matches!(a, Token::Name(n) if n == b"ActualText"))?;
                let Token::Text(s) = args.get(at + 1)? else { return None };
                s.clone()
            }
        };
        Some(match raw.strip_prefix(&[0xFE, 0xFF]) {
            Some(b) => {
                let units: Vec<u16> = b.as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes(*c)).collect();
                String::from_utf16_lossy(&units)
            }
            None => String::from_utf8_lossy(&raw).into_owned(),
        })
    }

    fn show(&mut self, s: &[u8], state: &State, text: &mut Matrix) {
        let Some(font) = &state.font else { return };
        let em = state.size * font.em;
        for (code, bytes) in font.split(s) {
            let width = font.width(code);
            let shape = Matrix([em * state.stretch, 0.0, 0.0, em, 0.0, state.rise]).then(text).then(&state.ctm);
            self.sheet.glyph(&shape, width, font.text(code), &font.name, state.hidden);
            let blank = if bytes == 1 && code == 32 { state.word } else { 0.0 };
            *text = Matrix::shift((width * em + state.spacing + blank) * state.stretch, 0.0).then(text);
        }
    }

    fn form(&mut self, form: &'a Stream, resources: Option<&'a Dictionary>, state: &State, depth: usize) {
        let Ok(content) = form.get_plain_content() else { return };
        let mut state = state.clone();
        if let Some(m) = lookup(self.doc, &form.dict, b"Matrix").and_then(|m| Matrix::read(&self.numbers(m))) {
            state.ctm = m.then(&state.ctm);
        }
        let own = lookup(self.doc, &form.dict, b"Resources").and_then(|o| o.as_dict().ok());
        self.run(&content, own.or(resources), state, depth + 1);
    }

    fn run(&mut self, content: &[u8], resources: Option<&'a Dictionary>, mut state: State, depth: usize) {
        let mut stack: Vec<State> = Vec::new();
        let (mut text, mut line) = (Matrix::ONE, Matrix::ONE);
        let mut path = Path::default();
        // Spans that say what they read as, and where they begin.
        let mut spans: Vec<Option<(usize, String)>> = Vec::new();
        let mut args: Vec<Token<'_>> = Vec::new();
        let mut tokens = Lexer::new(content);
        while let Some(t) = tokens.next() {
            self.left = self.left.saturating_sub(1);
            if self.left == 0 {
                return;
            }
            let Token::Word(op) = t else {
                args.push(t);
                continue;
            };
            let num = |i: usize| match args.get(i) {
                Some(Token::Number(n)) if n.is_finite() => *n,
                _ => 0.0,
            };
            let map = || (args.len() >= 6).then(|| Matrix([num(0), num(1), num(2), num(3), num(4), num(5)]));
            let point = |i: usize| state.ctm.at((num(i), num(i + 1)));
            match op {
                b"q" => stack.push(state.clone()),
                b"Q" => state = stack.pop().unwrap_or(state),
                b"cm" => state.ctm = map().map_or(state.ctm, |m| m.then(&state.ctm)),
                b"BT" => (text, line) = (Matrix::ONE, Matrix::ONE),
                b"Tf" => {
                    if let Some(Token::Name(name)) = args.first() {
                        state.font = self.font(resources, name);
                    }
                    state.size = num(1);
                }
                b"Tc" => state.spacing = num(0),
                b"Tw" => state.word = num(0),
                b"Tz" => state.stretch = num(0) / 100.0,
                b"TL" => state.leading = num(0),
                b"Ts" => state.rise = num(0),
                b"Tr" => state.hidden = num(0) == 3.0,
                b"Tm" => {
                    line = map().unwrap_or(line);
                    text = line;
                }
                b"Td" | b"TD" => {
                    if op == b"TD" {
                        state.leading = -num(1);
                    }
                    line = Matrix::shift(num(0), num(1)).then(&line);
                    text = line;
                }
                b"T*" | b"'" | b"\"" => {
                    if op == b"\"" {
                        (state.word, state.spacing) = (num(0), num(1));
                    }
                    line = Matrix::shift(0.0, -state.leading).then(&line);
                    text = line;
                    if let Some(Token::Text(s)) = args.last() {
                        self.show(s, &state, &mut text);
                    }
                }
                b"Tj" | b"TJ" => {
                    for a in &args {
                        match a {
                            Token::Text(s) => self.show(s, &state, &mut text),
                            Token::Number(n) if n.is_finite() => {
                                text = Matrix::shift(-n / 1000.0 * state.size * state.stretch, 0.0).then(&text);
                            }
                            _ => {}
                        }
                    }
                }
                b"m" => {
                    path.start = Some(point(0));
                    path.at = path.start;
                }
                b"l" => path.line(point(0)),
                b"c" | b"v" | b"y" => {
                    path.curved = true;
                    path.at = Some(point(if op == b"c" { 4 } else { 2 }));
                }
                b"h" => {
                    if let Some(s) = path.start
                        && path.at != Some(s)
                    {
                        path.line(s);
                    }
                }
                b"re" => {
                    let (x, y) = (num(0), num(1));
                    path.boxes.push((state.ctm.at((x, y)), state.ctm.at((x + num(2), y + num(3)))));
                }
                b"S" | b"s" | b"B" | b"B*" | b"b" | b"b*" | b"f" | b"F" | b"f*" | b"n" => {
                    let path = std::mem::take(&mut path);
                    let stroked = !op.eq_ignore_ascii_case(b"f") && op != b"f*";
                    // A figure of curves is a picture, and so is a filled
                    // shape that is not a box.
                    if op != b"n" && !path.curved {
                        if path.lines.is_empty() || stroked {
                            path.boxes.iter().chain(&path.lines).for_each(|(p, q)| self.sheet.bar(*p, *q));
                        } else if let Some((p, q)) = path.sides() {
                            self.sheet.bar(p, q);
                        }
                    }
                }
                b"Do" => {
                    if let Some(Token::Name(name)) = args.first()
                        && depth < DEEP
                        && let Some(x) = self.resource(resources, b"XObject", name)
                        && let Object::Stream(x) = resolve(self.doc, x)
                        && lookup(self.doc, &x.dict, b"Subtype").and_then(|o| o.as_name().ok()) == Some(b"Form")
                    {
                        self.form(x, resources, &state, depth);
                    }
                }
                b"ID" => {
                    // An image of one dot is how `dvips` draws a rule.
                    let is = |key: &[u8]| args.iter().position(|a| matches!(a, Token::Name(n) if n == key));
                    let one = |short: &[u8], long: &[u8]| {
                        let at = is(short).or_else(|| is(long));
                        at.is_some_and(|i| args.get(i + 1) == Some(&Token::Number(1.0)))
                    };
                    if one(b"W", b"Width") && one(b"H", b"Height") {
                        self.sheet.bar(state.ctm.at((0.0, 0.0)), state.ctm.at((1.0, 1.0)));
                    }
                    tokens.skip_image();
                }
                b"BMC" => spans.push(None),
                b"BDC" => {
                    let says = self.reads_as(&args, resources);
                    spans.push(says.map(|s| (self.sheet.len(), s)));
                }
                b"EMC" => {
                    if let Some((from, says)) = spans.pop().flatten() {
                        self.sheet.replace(from, &says);
                    }
                }
                _ => {}
            }
            args.clear();
        }
    }
}
