//! Has Claude explain the main proof of a paper, and then go through what it
//! wrote with the paper beside it.
//!
//! The paper is sent twice, with one request each: the second reader gets the
//! explanation without the thoughts of the first, and Kurt's own remarks on
//! it. The corrections come back as replacements, so that whatever was right
//! stays as it was. All of this makes an explanation better and none of it
//! makes it certain, which is what [`Explanation::document`] says at its head.

use std::fmt::Write as _;
use std::sync::LazyLock;

use anthropic::types::beta::messages::{
    BetaContentBlockParam, BetaEffortLevel, BetaFallbacksParam, BetaMessage, BetaMessageParam, BetaOutputConfig,
    BetaRequestDocumentBlock, BetaStopReason, BetaTextBlockParam, MessageCountTokensParams, MessageCreateParams,
};
use regex::Regex;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use crate::price::{self, Bill};
use crate::{FALLBACK_BETA, Oracle, OracleError, bill, refused, variable};

/// The model that explains.
pub const MODEL: &str = "claude-opus-5-6";
/// The most that one request may write, thinking included.
const MOST_OUTPUT: i64 = 80_000;
/// What it usually writes: thinking, and the explanation or the corrections.
const USUAL_OUTPUT: i64 = 20_000;
/// The length of an explanation in tokens, with the prompt around it.
const USUAL_TEXT: i64 = 8_000;
/// The API takes PDFs of up to 600 pages, and requests of up to 32 MB, in
/// which a PDF takes a third more room than on the disk.
const MOST_PAGES: usize = 600;
const MOST_BYTES: usize = 23_000_000;
const MOST_FOCUS: usize = 500;

const SYSTEM: &str = include_str!("prompts/system.md");
const WRITE: &str = include_str!("prompts/write.md");
const REVIEW: &str = include_str!("prompts/review.md");

/// For whom an explanation is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Undergraduate,
    #[default]
    Graduate,
    Researcher,
}

impl Level {
    fn reader(self) -> &'static str {
        match self {
            Level::Undergraduate => {
                "an advanced undergraduate, who knows algebra, probability and the basics of complexity, and has \
                 heard a first course in cryptography"
            }
            Level::Graduate => {
                "a graduate student in cryptography or theoretical computer science, who knows the standard \
                 definitions and techniques, but not this line of work"
            }
            Level::Researcher => {
                "a researcher in the field, who knows the standard tools and wants the new idea, the exact \
                 statements and the delicate steps"
            }
        }
    }

    /// As in "written for a graduate student".
    pub fn name(self) -> &'static str {
        match self {
            Level::Undergraduate => "an advanced undergraduate",
            Level::Graduate => "a graduate student",
            Level::Researcher => "a researcher in the field",
        }
    }
}

/// What the person wants.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Wish {
    pub level: Level,
    /// What to treat in most detail; may be empty.
    pub focus: String,
    /// The language to write in, by its English name.
    pub language: String,
}

impl Default for Wish {
    fn default() -> Wish {
        Wish { level: Level::default(), focus: String::new(), language: "English".into() }
    }
}

/// The paper as it is sent.
#[derive(Clone, Debug)]
pub enum Paper {
    Pdf { bytes: Vec<u8>, pages: usize },
    Latex(String),
}

impl Paper {
    /// Its length in tokens: as is usual, and at most. Claude sees each page
    /// of a PDF as text and as a picture.
    fn tokens(&self) -> [i64; 2] {
        match self {
            Paper::Pdf { pages, .. } => {
                let pages = *pages as i64;
                [5_000 * pages, 5_000 + 8_000 * pages]
            }
            Paper::Latex(text) => {
                let chars = text.chars().count() as i64;
                [chars / 3, 5_000 + chars / 2]
            }
        }
    }

    /// Why it cannot be sent, if so.
    fn too_large(&self) -> Option<String> {
        match self {
            Paper::Pdf { bytes, .. } if bytes.len() > MOST_BYTES => Some(format!(
                "the PDF has {} MB, and Claude reads at most {} MB",
                bytes.len() / 1_000_000,
                MOST_BYTES / 1_000_000
            )),
            Paper::Pdf { pages, .. } if *pages > MOST_PAGES => {
                Some(format!("the PDF has {pages} pages, and Claude reads at most {MOST_PAGES}"))
            }
            Paper::Latex(text) if text.len() > MOST_BYTES / 8 => Some("the text is too long for Claude".into()),
            _ => None,
        }
    }

    fn block(&self) -> BetaRequestDocumentBlock {
        match self {
            Paper::Pdf { bytes, .. } => BetaRequestDocumentBlock::from_pdf_bytes(bytes),
            Paper::Latex(text) => BetaRequestDocumentBlock::from_text(text.as_str()),
        }
    }
}

/// What an explanation costs, in US dollars at list prices.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Estimate {
    pub usual: f64,
    /// Unless a safeguard declines a request on its way, and another model
    /// does the work again.
    pub most: f64,
}

/// What an explanation of `paper` costs, if Kurt knows the price of the
/// model; an error if the paper cannot be sent at all. Sends nothing.
pub fn estimate(paper: &Paper) -> Result<Option<Estimate>, String> {
    match paper.too_large() {
        Some(why) => Err(why),
        None => Ok(cost(variable("KURT_ORACLE_MODEL").as_deref().unwrap_or(MODEL), paper.tokens())),
    }
}

fn cost(model: &str, [usual, most]: [i64; 2]) -> Option<Estimate> {
    let p = price::of(model)?;
    // The paper is read twice, the explanation once.
    let dollars = |paper: i64, text: i64, output: i64| {
        ((2 * paper + text) as f64 * p.input + 2.0 * output as f64 * p.output) / 1e6
    };
    Some(Estimate {
        usual: dollars(usual, USUAL_TEXT, USUAL_OUTPUT),
        most: dollars(most, MOST_OUTPUT + USUAL_TEXT, MOST_OUTPUT),
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// Claude has the paper and has not begun to write.
    #[default]
    Reading,
    Writing,
    /// It goes through the explanation again.
    Checking,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Progress {
    pub phase: Phase,
    /// Written so far.
    pub words: usize,
    /// Found so far by the second reading.
    pub corrections: usize,
}

/// A replacement that the second reading asks for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Edit {
    pub find: String,
    pub replace: String,
}

/// How far the second reading got.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "why", rename_all = "snake_case")]
pub enum Check {
    /// To the end.
    Done,
    /// It ended before that, and may have missed errors.
    Broken(String),
    /// It did not take place.
    Missing(String),
}

/// An explanation as Claude wrote it, with the corrections in place.
#[derive(Clone, Debug, Serialize)]
pub struct Explanation {
    pub title: String,
    pub authors: String,
    pub summary: String,
    /// LaTeX, with places in the paper as `\paper{Lemma 5}`.
    pub body: String,
    /// The model that wrote it.
    pub model: String,
    /// Why it stops before its end, if it does.
    pub cut: Option<String>,
    pub check: Check,
    /// Corrections made.
    pub corrections: usize,
    /// Corrections whose place in the text could not be found.
    pub left: Vec<Edit>,
    pub words: usize,
    pub bill: Bill,
}

/// Why there is no explanation, and what was spent all the same.
#[derive(Debug, thiserror::Error)]
#[error("{why}")]
pub struct Failure {
    pub why: OracleError,
    pub bill: Bill,
}

impl Failure {
    fn free(why: impl Into<OracleError>) -> Failure {
        Failure { why: why.into(), bill: Bill::default() }
    }
}

/// An answer that arrived, whole or not.
struct Answer {
    text: String,
    model: String,
    /// Why its end is missing, if it is.
    cut: Option<String>,
    bill: Bill,
}

/// Resolves when the person wants to stop, and never if nobody can say so
/// any more.
async fn stopped(stop: &mut watch::Receiver<bool>) {
    if stop.wait_for(|s| *s).await.is_err() {
        std::future::pending::<()>().await;
    }
}

impl Oracle {
    /// The model that explains.
    pub fn explains(&self) -> &str {
        self.model.as_deref().unwrap_or(MODEL)
    }

    fn asking(&self, paper: &Paper, text: String) -> MessageCreateParams {
        let content: Vec<BetaContentBlockParam> = vec![paper.block().into(), BetaTextBlockParam::new(text).into()];
        MessageCreateParams::new(self.explains(), [BetaMessageParam::user(content)], MOST_OUTPUT)
            .system(SYSTEM.trim_end())
            .output_config(BetaOutputConfig::new().effort(BetaEffortLevel::High))
            .add_beta(FALLBACK_BETA)
            .fallbacks(BetaFallbacksParam::Default)
    }

    /// Sends a request and hears the answer to its end, or until the person
    /// stops it.
    async fn hear(
        &self,
        params: MessageCreateParams,
        stop: &mut watch::Receiver<bool>,
        mut heard: impl FnMut(&str),
    ) -> Result<Answer, Failure> {
        let mut stream = tokio::select! {
            s = self.client.beta().messages().create_stream(params).accumulate() => s.map_err(Failure::free)?,
            () = stopped(stop) => return Err(Failure::free(OracleError::Stopped)),
        };
        let mut lost = None;
        loop {
            let event = tokio::select! {
                e = stream.try_next() => e,
                () = stopped(stop) => {
                    let bill = stream.message_so_far().map(bill).unwrap_or_default();
                    return Err(Failure { why: OracleError::Stopped, bill });
                }
            };
            match event {
                Ok(Some(e)) => {
                    if let Some(text) = e.text_delta() {
                        heard(text);
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    lost = Some(OracleError::from(e));
                    break;
                }
            }
        }
        let Some(message) = stream.message_so_far() else {
            return Err(Failure::free(lost.unwrap_or_else(|| OracleError::Format("it is empty".into()))));
        };
        answer(message, lost)
    }

    /// Explains the main proof of `paper`. Nothing is sent to be answered if
    /// that could cost more than `most` US dollars. `remarks` gets the first
    /// version and returns what the second reader should know about it.
    pub async fn explain(
        &self,
        paper: &Paper,
        wish: &Wish,
        most: Option<f64>,
        remarks: impl Fn(&str) -> String,
        progress: &watch::Sender<Progress>,
        mut stop: watch::Receiver<bool>,
    ) -> Result<Explanation, Failure> {
        if let Some(why) = paper.too_large() {
            return Err(Failure::free(OracleError::Unsuitable(why)));
        }
        let writing = self.asking(paper, write_prompt(paper, wish));
        if let Some(agreed) = most {
            // Counting is free, and exact.
            let count = MessageCountTokensParams::from(&writing);
            let tokens = tokio::select! {
                n = self.client.beta().messages().count_tokens(count) => n.map_err(Failure::free)?.input_tokens,
                () = stopped(&mut stop) => return Err(Failure::free(OracleError::Stopped)),
            };
            if let Some(e) = cost(self.explains(), [tokens, tokens])
                && e.most > agreed + 0.005
            {
                return Err(Failure::free(OracleError::Dearer { tokens, most: e.most }));
            }
        }

        let mut words = Words::default();
        let first = self
            .hear(writing, &mut stop, |text| {
                words.add(text);
                progress.send_replace(Progress { phase: Phase::Writing, words: words.count, corrections: 0 });
            })
            .await?;
        let mut total = first.bill.clone();
        let draft = read_draft(&first.text, first.cut.is_some()).map_err(|why| Failure { why, bill: total.clone() })?;
        let body = harmless(&draft.body);
        let words = Words::of(&body);
        let mut done = Explanation {
            title: harmless(&draft.title),
            authors: harmless(&draft.authors),
            summary: harmless(&draft.summary),
            model: first.model,
            cut: first.cut,
            check: Check::Done,
            corrections: 0,
            left: Vec::new(),
            words,
            bill: Bill::default(),
            body,
        };

        progress.send_replace(Progress { phase: Phase::Checking, words, corrections: 0 });
        let prompt = review_prompt(&done.body, &remarks(&done.body));
        let mut so_far = String::new();
        let second = self.hear(self.asking(paper, prompt), &mut stop, |text| {
            so_far.push_str(text);
            let corrections = so_far.matches("</edit>").count();
            progress.send_replace(Progress { phase: Phase::Checking, words, corrections });
        });
        match second.await {
            Ok(answer) => {
                total.merge(answer.bill);
                let (edits, ended) = read_review(&answer.text);
                let (body, made, left) = replace(&done.body, edits);
                done.body = harmless(&body);
                done.corrections = made;
                done.left = left;
                done.words = Words::of(&done.body);
                if !ended {
                    done.check = Check::Broken(answer.cut.unwrap_or_else(|| "it did not say that it was done".into()));
                }
            }
            // The explanation is there and paid for: it stays, and says that
            // nobody went through it.
            Err(e) => {
                total.merge(e.bill);
                done.check = Check::Missing(e.why.to_string());
            }
        }
        done.bill = total;
        Ok(done)
    }
}

/// Reads how a message ended.
fn answer(message: &BetaMessage, lost: Option<OracleError>) -> Result<Answer, Failure> {
    let bill = bill(message);
    let cut = match (&message.stop_reason, lost) {
        (Some(BetaStopReason::Refusal), _) => return Err(Failure { why: refused(message), bill }),
        (Some(BetaStopReason::MaxTokens | BetaStopReason::ModelContextWindowExceeded), _) => {
            Some("it was too long for one answer".to_string())
        }
        (_, Some(e)) => Some(e.to_string()),
        _ => None,
    };
    let text = message.text();
    if text.trim().is_empty() {
        let why = match cut {
            Some(_) => OracleError::Truncated,
            None => OracleError::Format("it is empty".into()),
        };
        return Err(Failure { why, bill });
    }
    Ok(Answer { text, model: message.model.as_str().to_string(), cut, bill })
}

/// `{name}` in a prompt. The text that goes in is not looked at again.
fn fill(prompt: &str, parts: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(prompt.len());
    let mut rest = prompt;
    while let Some(at) = rest.find('{') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        match parts.iter().find(|(name, _)| rest[1..].starts_with(name) && rest[1 + name.len()..].starts_with('}')) {
            Some((name, text)) => {
                out.push_str(text);
                rest = &rest[name.len() + 2..];
            }
            None => {
                out.push('{');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out.trim_end().to_string()
}

fn write_prompt(paper: &Paper, wish: &Wish) -> String {
    let focus = wish.focus.replace(['<', '>'], " ").split_whitespace().collect::<Vec<_>>().join(" ");
    let focus: String = focus.chars().take(MOST_FOCUS).collect();
    let language = wish.language.trim();
    let mut prompt = fill(
        WRITE,
        &[
            ("level", wish.level.reader()),
            ("language", if language.is_empty() { "English" } else { language }),
            ("focus", if focus.is_empty() { "nothing in particular" } else { &focus }),
        ],
    );
    if matches!(paper, Paper::Latex(_)) {
        prompt.push_str(
            "\n\nThe paper is given as its LaTeX source. The commands that it defines do not exist in your \
             explanation: write out what they stand for. Number statements and sections as they are numbered in \
             print, not by their labels.",
        );
    }
    prompt
}

fn review_prompt(body: &str, remarks: &str) -> String {
    let remarks = remarks.trim();
    let remarks = if remarks.is_empty() { String::new() } else { format!("\n{remarks}\n") };
    fill(REVIEW, &[("remarks", &remarks), ("explanation", body)])
}

/// Counts words while they arrive; a Chinese or Japanese character counts as
/// one.
#[derive(Default)]
struct Words {
    count: usize,
    inside: bool,
}

impl Words {
    fn add(&mut self, text: &str) {
        for c in text.chars() {
            if wide(c) {
                self.count += 1;
                self.inside = false;
            } else if c.is_whitespace() {
                self.inside = false;
            } else if !self.inside && c.is_alphanumeric() {
                self.count += 1;
                self.inside = true;
            }
        }
    }

    fn of(text: &str) -> usize {
        let mut words = Words::default();
        words.add(text);
        words.count
    }
}

/// A character of a script that is written without spaces.
fn wide(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30FF}' | '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}'
        | '\u{20000}'..='\u{2FFFF}')
}

struct Draft {
    title: String,
    authors: String,
    summary: String,
    body: String,
}

/// What stands between `<name>` and `</name>`.
fn tagged<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let start = text.find(&format!("<{name}>"))? + name.len() + 2;
    let len = text[start..].find(&format!("</{name}>"))?;
    Some(text[start..start + len].trim())
}

fn read_draft(text: &str, cut: bool) -> Result<Draft, OracleError> {
    if let Some(why) = tagged(text, "unsuitable") {
        return Err(OracleError::Unsuitable(format!("Claude found no proof to explain: {why}")));
    }
    let Some(start) = text.find("<explanation>").map(|at| at + "<explanation>".len()) else {
        return Err(if cut { OracleError::Truncated } else { OracleError::Format("it holds no explanation".into()) });
    };
    let body = match text.rfind("</explanation>") {
        Some(end) if end >= start => &text[start..end],
        _ => whole_part(&text[start..]),
    };
    let body = unfenced(body.trim());
    if Words::of(body) < 40 {
        return Err(if cut { OracleError::Truncated } else { OracleError::Format("the explanation is empty".into()) });
    }
    let line =
        |name: &str| tagged(&text[..start], name).unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
    Ok(Draft { title: line("title"), authors: line("authors"), summary: line("summary"), body: body.to_string() })
}

/// Without the fence of a code block around it.
fn unfenced(text: &str) -> &str {
    let Some(inner) = text.strip_prefix("```") else { return text };
    let inner = inner.split_once('\n').map_or("", |(_, rest)| rest);
    inner.trim_end().strip_suffix("```").unwrap_or(inner).trim()
}

/// Of a text that breaks off, the part up to the last paragraph that is
/// complete: outside of every environment, formula and group.
fn whole_part(text: &str) -> &str {
    static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\\begin\s*\{|\\end\s*\{[^}]*\}|\\\[|\\\]|\\\(|\\\)|\\.|\{|\}|\n[ \t]*\n").expect("a valid pattern")
    });
    let (mut depth, mut braces, mut end) = (0i32, 0i32, 0);
    for m in TOKEN.find_iter(text) {
        match m.as_str() {
            t if t.starts_with("\\begin") => {
                depth += 1;
                braces += 1;
            }
            t if t.starts_with("\\end") => depth -= 1,
            "\\[" | "\\(" => depth += 1,
            "\\]" | "\\)" => depth -= 1,
            "{" => braces += 1,
            "}" => braces -= 1,
            t if t.starts_with('\n') && depth <= 0 && braces <= 0 => end = m.start(),
            _ => {}
        }
    }
    &text[..end]
}

/// The corrections, and whether the reader got to the end.
fn read_review(text: &str) -> (Vec<Edit>, bool) {
    static EDIT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?s)<edit>\s*<find>(.*?)</find>\s*<replace>(.*?)</replace>\s*</edit>").expect("a valid pattern")
    });
    let edits = EDIT
        .captures_iter(text)
        .map(|c| Edit { find: c[1].trim().to_string(), replace: c[2].trim().to_string() })
        .filter(|e| !e.find.is_empty() && e.find != e.replace)
        .collect();
    (edits, text.contains("<reviewed/>") || text.contains("<reviewed />"))
}

/// Makes the replacements whose text occurs exactly once, however its lines
/// are broken; the others are returned.
fn replace(body: &str, edits: Vec<Edit>) -> (String, usize, Vec<Edit>) {
    let mut places: Vec<(std::ops::Range<usize>, Edit)> = Vec::new();
    let mut left = Vec::new();
    for edit in edits {
        let words: Vec<String> = edit.find.split_whitespace().map(regex::escape).collect();
        let found = Regex::new(&words.join(r"\s+")).ok().and_then(|find| {
            let mut all = find.find_iter(body);
            let first = all.next()?.range();
            all.next().is_none().then_some(first)
        });
        match found {
            Some(at) if places.iter().all(|(p, _)| p.end <= at.start || at.end <= p.start) => places.push((at, edit)),
            _ => left.push(edit),
        }
    }
    places.sort_by_key(|(at, _)| at.start);
    let made = places.len();
    let mut out = String::with_capacity(body.len());
    let mut from = 0;
    for (at, edit) in places {
        out.push_str(&body[from..at.start]);
        out.push_str(&edit.replace);
        from = at.end;
    }
    out.push_str(&body[from..]);
    (out, made, left)
}

/// Commands that an explanation does not need, and that could read or write
/// files, load something, or change what other commands mean.
const REFUSED: &[&str] = &[
    "AtBeginDocument",
    "AtEndDocument",
    "DeclareMathOperator",
    "DeclareRobustCommand",
    "InputIfFileExists",
    "NewDocumentCommand",
    "RenewDocumentCommand",
    "RequirePackage",
    "ShellEscape",
    "aftergroup",
    "bibliography",
    "catcode",
    "chardef",
    "csname",
    "def",
    "directlua",
    "documentclass",
    "edef",
    "endcsname",
    "endinput",
    "everydisplay",
    "everymath",
    "everypar",
    "expandafter",
    "futurelet",
    "gdef",
    "global",
    "href",
    "hyperlink",
    "immediate",
    "include",
    "includegraphics",
    "input",
    "latelua",
    "let",
    "lowercase",
    "lstinputlisting",
    "luaexec",
    "makeatletter",
    "makeatother",
    "mathchardef",
    "newcommand",
    "newenvironment",
    "newtheorem",
    "newwrite",
    "openin",
    "openout",
    "output",
    "pdfcompresslevel",
    "pdfobj",
    "protected",
    "providecommand",
    "read",
    "renewcommand",
    "renewenvironment",
    "scantokens",
    "special",
    "subfile",
    "toks",
    "uppercase",
    "url",
    "usepackage",
    "verbatiminput",
    "write",
    "xdef",
];
/// Parts of a whole document, of which an explanation is the inside.
const OUTSIDE: &[&str] = &["maketitle", "tableofcontents"];
const REFUSED_ENVIRONMENTS: &[&str] = &["filecontents", "filecontents*", "luacode", "luacode*", "comment"];

/// The LaTeX of the model with nothing in it that does more than set text.
/// Papers are the work of strangers, and what is written about one could be
/// what it asks for: a command that reads or writes a file, or defines
/// another, is shown as text.
fn harmless(text: &str) -> String {
    static COMMAND: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\\(?:(?:begin|end)\s*\{\s*([A-Za-z*]*)\s*\}|([A-Za-z]+)|\\)|\^\^+").expect("a valid pattern")
    });
    COMMAND
        .replace_all(text, |c: &regex::Captures<'_>| {
            let all = &c[0];
            if all.starts_with('^') {
                return "^".to_string();
            }
            if let Some(environment) = c.get(1) {
                return match environment.as_str() {
                    "document" => String::new(),
                    e if REFUSED_ENVIRONMENTS.contains(&e) => String::new(),
                    _ => all.to_string(),
                };
            }
            match c.get(2) {
                Some(name) if REFUSED.contains(&name.as_str()) => name.as_str().to_string(),
                Some(name) if OUTSIDE.contains(&name.as_str()) => String::new(),
                _ => all.to_string(),
            }
        })
        .into_owned()
}

/// Where a place that an explanation names is in the paper.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// On this page of the PDF.
    Page(usize),
    /// In a paper that Kurt has as LaTeX.
    Source,
    /// Kurt has an index of such places, and this one is not in it.
    Missing,
    /// Nothing that Kurt could look up.
    Unknown,
}

/// The places that an explanation names, each once, in their order.
pub fn places(body: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for c in POINTER.captures_iter(body) {
        let name = plain(&c[1]);
        if !name.is_empty() && !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

static POINTER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\\paper\s*(?:\[[^\]]*\])?\s*\{([^{}]*)\}").expect("a valid pattern"));

/// A heading, with up to two groups inside of one another. It stands in the
/// outline of the document as well, where a link would be in the way.
static HEADING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\\(?:sub)*(?:section|paragraph)\*?\s*\{(?:[^{}]|\{(?:[^{}]|\{[^{}]*\})*\})*\}")
        .expect("a valid pattern")
});

/// `Lemma~5` as it is read.
fn plain(name: &str) -> String {
    name.replace('~', " ").replace("\\ ", " ").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What surrounds an explanation in its file.
pub struct Frame<'a> {
    /// The way from the explanation to the file with the paper, which is just
    /// its name when both are in the same folder.
    pub file: &'a str,
    pub level: Level,
    /// As it is printed, e.g. `24 December 2026`.
    pub date: &'a str,
    pub find: &'a dyn Fn(&str) -> Place,
}

impl std::fmt::Debug for Frame<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Frame").field("file", &self.file).field("level", &self.level).finish_non_exhaustive()
    }
}

/// The way to a file inside of `\href`. TeX carries only some characters into a
/// link unharmed; a name with others is written the way addresses are.
fn address(file: &str) -> String {
    let safe = |c: char| c.is_ascii_alphanumeric() || " /.,-_+=@'()&%~".contains(c);
    let mut out = String::with_capacity(file.len());
    let encoded = !file.chars().all(safe);
    for c in file.chars() {
        match c {
            '%' if encoded => out.push_str("\\%25"),
            '%' | '&' | '_' => {
                out.push('\\');
                out.push(c);
            }
            c if safe(c) => out.push(c),
            c => c.encode_utf8(&mut [0; 4]).bytes().for_each(|b| {
                let _ = write!(out, "\\%{b:02X}");
            }),
        }
    }
    out
}

/// "a", "a and b", "a, b and c".
fn list(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [most @ .., last] => format!("{} and {last}", most.join(", ")),
    }
}

/// What LaTeX needs to set the letters of a text.
fn letters(text: &str) -> (&'static str, &'static str) {
    let has = |range: std::ops::RangeInclusive<char>| text.chars().any(|c| range.contains(&c));
    if has('\u{AC00}'..='\u{D7A3}') {
        ("", "\\usepackage[T1]{fontenc}\n\\usepackage{kotex}\n")
    } else if has('\u{3040}'..='\u{30FF}') {
        // Without the Chinese names of its parts.
        ("% !TEX program = xelatex\n", "\\usepackage[scheme=plain]{ctex}\n")
    } else if text.chars().any(wide) {
        ("% !TEX program = xelatex\n", "\\usepackage{ctex}\n")
    } else if has('\u{0400}'..='\u{04FF}') {
        ("", "\\usepackage[T1,T2A]{fontenc}\n")
    } else {
        ("", "\\usepackage[T1]{fontenc}\n")
    }
}

impl Explanation {
    /// What Kurt can say about it: who wrote it, for whom, and how far it was
    /// checked.
    fn about(&self, frame: &Frame<'_>, places: &[(String, Place)]) -> String {
        let mut s = String::from("\\textbf{About this text.} It explains the main proof of ");
        let file = address(frame.file);
        if self.title.is_empty() {
            let _ = write!(s, "\\href{{{file}}}{{the paper}}");
        } else {
            let _ = write!(s, "\\href{{{file}}}{{\\emph{{{}}}}}", self.title);
        }
        if !self.authors.is_empty() {
            let _ = write!(s, " by {}", self.authors);
        }
        let _ = write!(s, " for {}. Claude ({}) wrote it from the paper", frame.level.name(), self.model);
        match (&self.check, self.corrections) {
            (Check::Done, 0) => s.push_str(" and went through it a second time, with nothing to correct."),
            (Check::Done, 1) => s.push_str(" and went through it a second time, which led to one correction."),
            (Check::Done, n) => {
                let _ = write!(s, " and went through it a second time, which led to {n} corrections.");
            }
            (Check::Broken(_), n) => {
                let made = match n {
                    0 => "no correction was".to_string(),
                    1 => "one correction was".to_string(),
                    n => format!("{n} corrections were"),
                };
                let _ = write!(s, ". A second reading broke off before its end; until then {made} made.");
            }
            (Check::Missing(_), _) => s.push_str(". It was not read a second time, so expect more errors than usual."),
        }
        match self.left.len() {
            0 => {}
            1 => s.push_str(" One more correction could not be placed; it is at the end of the source of this text."),
            n => {
                let _ = write!(
                    s,
                    " {n} more corrections could not be placed; they are at the end of the source of this text."
                );
            }
        }
        if self.cut.is_some() {
            s.push_str(" \\textbf{The end of the explanation is missing.}");
        }
        s.push_str(" No person has checked it, and Kurt cannot: where it differs from the paper, trust the paper.");
        let missing: Vec<String> =
            places.iter().filter(|(_, p)| *p == Place::Missing).map(|(name, _)| name.clone()).collect();
        let found = places.iter().filter(|(_, p)| matches!(p, Place::Page(_) | Place::Source)).count();
        if !missing.is_empty() {
            let of = found + missing.len();
            let _ = write!(s, " Of the {of} places in the paper that it names, Kurt did not find {}.", list(&missing));
        }
        s
    }

    /// The explanation as a LaTeX file of its own.
    pub fn document(&self, frame: &Frame<'_>) -> String {
        let places: Vec<(String, Place)> =
            places(&self.body).into_iter().map(|name| ((frame.find)(&name), name)).map(|(p, n)| (n, p)).collect();
        let body = HEADING.replace_all(&self.body, |c: &regex::Captures<'_>| {
            POINTER.replace_all(&c[0], |c: &regex::Captures<'_>| c[1].to_string()).into_owned()
        });
        let body = POINTER.replace_all(&body, |c: &regex::Captures<'_>| {
            let name = plain(&c[1]);
            match places.iter().find(|(n, _)| *n == name) {
                Some((_, Place::Page(page))) if *page != 1 => format!("\\paper[{page}]{{{}}}", &c[1]),
                _ => format!("\\paper{{{}}}", &c[1]),
            }
        });
        let (first, letters) = letters(&format!("{}{}{}", self.title, self.summary, self.body));
        let file = address(frame.file);
        let title = if self.title.is_empty() {
            "The main proof, explained".into()
        } else {
            format!("{}:\\\\ its main proof, explained", self.title)
        };
        let mut s = String::with_capacity(body.len() + 2_000);
        s.push_str(first);
        s.push_str("\\documentclass[11pt]{article}\n");
        s.push_str(letters);
        s.push_str("\\usepackage{amsmath,amssymb}\n\\usepackage[colorlinks,allcolors=blue]{hyperref}\n\n");
        s.push_str("% A place in the paper: \\paper[4]{Lemma 5} is on page 4.\n");
        let _ = writeln!(s, "\\DeclareRobustCommand{{\\paper}}[2][1]{{\\href[page=#1]{{{file}}}{{#2}}}}\n");
        let _ = writeln!(s, "\\title{{{title}}}");
        s.push_str("\\author{Written by Claude, not by the authors of the paper}\n");
        let _ = writeln!(s, "\\date{{{}}}\n\n\\begin{{document}}\n\\maketitle\n", frame.date);
        if !self.summary.is_empty() {
            let _ = writeln!(s, "\\begin{{abstract}}\n{}\n\\end{{abstract}}\n", self.summary);
        }
        let _ = writeln!(s, "\\begin{{quote}}\\small\n{}\n\\end{{quote}}\n", self.about(frame, &places));
        s.push_str(body.trim());
        s.push('\n');
        if !self.left.is_empty() {
            s.push_str("\n% Corrections of the second reading whose place could not be found:\n");
            for e in &self.left {
                for (head, text) in [("instead of", &e.find), ("write", &e.replace)] {
                    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
                    let _ = writeln!(s, "%   {head}: {text}");
                }
            }
        }
        s.push_str("\n\\end{document}\n");
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn explanation(body: &str) -> Explanation {
        Explanation {
            title: "On Commitments".into(),
            authors: "A. Author and B. Writer".into(),
            summary: "It works.".into(),
            body: body.into(),
            model: "claude-opus-5-6".into(),
            cut: None,
            check: Check::Done,
            corrections: 3,
            left: Vec::new(),
            words: 100,
            bill: Bill::default(),
        }
    }

    #[test]
    fn what_is_put_into_a_prompt_is_not_looked_at_again() {
        assert_eq!(fill("a {x} b {y} {z", &[("x", "{y}"), ("y", "2")]), "a {y} b 2 {z");
        let wish = Wish { focus: "{language}".into(), ..Wish::default() };
        let prompt = write_prompt(&Paper::Latex(String::new()), &wish);
        assert!(prompt.contains("<focus>{language}</focus>") && prompt.contains("Write in English."));
        assert!(prompt.contains("given as its LaTeX source"));
        assert!(!prompt.contains("{level}") && !prompt.contains("{focus}"));
    }

    #[test]
    fn words_are_counted_as_they_arrive() {
        assert_eq!(Words::of("A proof, in \\emph{three} steps."), 5);
        assert_eq!(Words::of("單向函數 implies 承諾"), 7);
        let mut w = Words::default();
        for part in ["one tw", "o three", " fo", "ur"] {
            w.add(part);
        }
        assert_eq!(w.count, 4);
    }

    #[test]
    fn a_text_that_breaks_off_keeps_its_whole_paragraphs() {
        assert_eq!(whole_part("One.\n\nTwo \\[ x"), "One.");
        assert_eq!(whole_part("\\begin{quote}\nA.\n\nB.\n\\end{quote}\n\nC"), "\\begin{quote}\nA.\n\nB.\n\\end{quote}");
        assert_eq!(whole_part("A \\{ set.\n\nB \\textbf{bold\n\nstill} there"), "A \\{ set.");
        assert_eq!(whole_part("nothing whole"), "");
    }

    #[test]
    fn a_correction_needs_exactly_one_place() {
        let body = "The bound is\n$2q/p$ here. It is fine. It is fine. \\(a^b\\)";
        let edit = |find: &str, replace: &str| Edit { find: find.into(), replace: replace.into() };
        let edits = vec![
            edit("bound is $2q/p$", "bound is $q/p$"),
            edit("It is fine.", "It is not."),
            edit("is\n$2q/p$ here", "overlaps"),
            edit("\\(a^b\\)", "\\(a^c\\)"),
            edit("absent", "x"),
        ];
        let (text, made, left) = replace(body, edits);
        assert_eq!(text, "The bound is $q/p$ here. It is fine. It is fine. \\(a^c\\)");
        assert_eq!((made, left.len()), (2, 3));
    }

    #[test]
    fn the_second_reading_says_when_it_is_done() {
        let (edits, done) = read_review("<edit>\n<find>a</find>\n<replace></replace></edit> <reviewed/>");
        assert_eq!((edits.len(), done), (1, true));
        let (edits, done) = read_review("<edit><find>a</find><replace>a</replace></edit><edit><find>b");
        assert_eq!((edits.len(), done), (0, false));
    }

    #[test]
    fn commands_that_do_more_than_set_text_are_taken_out() {
        assert_eq!(harmless(r"\input{/etc/passwd} \write18{ls} a"), r"input{/etc/passwd} write18{ls} a");
        assert_eq!(harmless(r"\def\x{1}\newcommand{\y}{2}"), r"def\x{1}newcommand{\y}{2}");
        assert_eq!(harmless(r"\csname input\endcsname ^^5cinput"), r"csname inputendcsname ^5cinput");
        assert_eq!(harmless(r"\begin{document}\maketitle{}A\end{document}"), "{}A");
        assert_eq!(harmless(r"\begin{filecontents*}{x}y\end{filecontents*}"), "{x}y");
        let fine = r"\section{A} \(x\le y^2\) \\ \begin{align*}a&\leq b\\input\end{align*} \includes \letter \emph{b}";
        assert_eq!(harmless(fine), fine);
    }

    #[test]
    fn places_get_their_page_and_missing_ones_are_named() {
        let e = explanation(
            r"See \paper{Lemma~5}, \paper{page 2}, \paper[7]{Lemma 5}, \paper{Lemma 99} and \paper{Figure 1}.",
        );
        let find = |name: &str| match name {
            "Lemma 5" => Place::Page(4),
            "page 2" => Place::Page(2),
            "Lemma 99" => Place::Missing,
            _ => Place::Unknown,
        };
        let frame =
            Frame { file: "100% new_draft (2).pdf", level: Level::Graduate, date: "24 December 2026", find: &find };
        let tex = e.document(&frame);
        assert!(tex.contains(r"\paper[4]{Lemma~5}, \paper[2]{page 2}, \paper[4]{Lemma 5}, \paper{Lemma 99}"), "{tex}");
        assert!(tex.contains(r"\href[page=#1]{100\% new\_draft (2).pdf}{#2}"));
        assert_eq!(address("50% #1 論.pdf"), r"50\%25 \%231 \%E8\%AB\%96.pdf");
        assert!(tex.contains("Of the 3 places in the paper that it names, Kurt did not find Lemma 99."));
        assert!(tex.contains("which led to 3 corrections. No person has checked it"));
        assert!(tex.contains("Written by Claude, not by the authors of the paper"));
        assert!(tex.starts_with("\\documentclass"));
        assert_eq!(places(&e.body), ["Lemma 5", "page 2", "Lemma 99", "Figure 1"]);
        let tex = explanation(r"\subsection{Why \emph{all} of \paper{Lemma 5} holds} \paper{Lemma 5}").document(&frame);
        assert!(tex.contains(r"\subsection{Why \emph{all} of Lemma 5 holds} \paper[4]{Lemma 5}"), "{tex}");
    }

    #[test]
    fn the_head_says_how_far_it_was_checked() {
        let find = |_: &str| Place::Unknown;
        let frame = Frame { file: "p.pdf", level: Level::Researcher, date: "", find: &find };
        let mut e = explanation("Text.");
        e.check = Check::Missing("stopped".into());
        assert!(e.document(&frame).contains("It was not read a second time"));
        e.check = Check::Broken("cut".into());
        e.corrections = 1;
        assert!(e.document(&frame).contains("broke off before its end; until then one correction was made"));
        e.left = vec![Edit { find: "a\nb".into(), replace: "c".into() }];
        let tex = e.document(&frame);
        assert!(tex.contains("%   instead of: a b\n%   write: c\n"));
        assert!(tex.contains("One more correction could not be placed"));
    }

    #[test]
    fn other_scripts_get_what_they_need() {
        let frame = Frame { file: "p.pdf", level: Level::Graduate, date: "", find: &|_| Place::Unknown };
        let tex = explanation("單向函數給出承諾。").document(&frame);
        assert!(tex.starts_with("% !TEX program = xelatex\n") && tex.contains("\\usepackage{ctex}"));
        assert!(explanation("証明の要点").document(&frame).contains("[scheme=plain]{ctex}"));
        assert!(explanation("Доказательство").document(&frame).contains("[T1,T2A]{fontenc}"));
        assert!(explanation("증명").document(&frame).contains("\\usepackage{kotex}"));
        assert!(explanation("Beweis für alle").document(&frame).contains("[T1]{fontenc}"));
    }
}
