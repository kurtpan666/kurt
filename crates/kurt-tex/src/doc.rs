//! The structure of a LaTeX document: sections, statements (theorem-like
//! environments) with their proofs, labels and what refers to them,
//! citations, macros and the bibliography, each anchored to a file and a
//! line. `\input` and friends are followed.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;
use std::sync::{Arc, LazyLock};

use regex::Regex;
use serde::Serialize;

use crate::bib::{Bib, BibItem, Labels};
use crate::detex::{
    Context, LabelText, Macro, detex_tokens, is_cite_command, is_math_env, is_ref_command, read_arg, read_group,
    read_optional, source,
};
use crate::lex::{Kind, LineIndex, Token, lex};

/// Loads a file by its path relative to the workspace.
pub type Loader<'a> = dyn Fn(&str) -> Option<String> + 'a;

/// Hands out a `.bib` file by its workspace-relative path.
pub type Shelf<'a> = dyn Fn(&str) -> Option<Arc<Bib>> + 'a;

/// A place in the sources: a file (index into [`TexDoc::files`]) and lines.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Loc {
    pub file: u32,
    pub line: u32,
    pub end_line: u32,
}

#[derive(Clone, Debug, Serialize)]
pub struct Section {
    /// 0 chapter, 1 section, 2 subsection, 3 subsubsection, 4 paragraph.
    pub level: u8,
    /// Empty for unnumbered sections.
    pub number: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub loc: Loc,
}

#[derive(Clone, Debug, Serialize)]
pub struct Proof {
    pub loc: Loc,
    pub text: String,
    pub sketch: bool,
    /// Ids of the statements the proof refers to.
    pub refs: Vec<String>,
    pub cites: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Statement {
    /// `theorem-2.1`; unique within the document.
    pub id: String,
    /// The environment as written.
    pub env: String,
    /// `theorem`, `lemma`, `definition`...
    pub kind: String,
    /// Empty when unnumbered.
    pub number: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    pub loc: Loc,
    pub text: String,
    /// Ids of the statements referred to in the statement itself.
    pub refs: Vec<String>,
    pub section_refs: Vec<String>,
    pub cites: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proof: Option<Proof>,
}

impl Statement {
    pub fn heading(&self) -> String {
        let word = capitalize(&self.kind);
        let mut h = if self.number.is_empty() { word } else { format!("{word} {}", self.number) };
        if let Some(t) = &self.title {
            h.push_str(&format!(" ({t})"));
        }
        h
    }

    pub fn provable(&self) -> bool {
        matches!(self.kind.as_str(), "theorem" | "lemma" | "corollary" | "proposition" | "claim")
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Label {
    pub name: String,
    /// `section`, `equation`, `figure`, `table`, `algorithm`, `item` or a
    /// statement kind.
    pub kind: String,
    pub number: String,
    /// The statement the label belongs to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub statement: Option<String>,
    pub loc: Loc,
}

impl Label {
    /// "Lemma 3", "Section 2.1", "(7)".
    pub fn display(&self) -> String {
        match self.kind.as_str() {
            "equation" => format!("({})", self.number),
            "" => self.number.clone(),
            k => format!("{} {}", capitalize(k), self.number),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
    Info,
}

#[derive(Clone, Debug, Serialize)]
pub struct Diagnostic {
    pub severity: Severity,
    pub code: &'static str,
    pub message: String,
    pub loc: Loc,
}

/// A paragraph of the body as plain text.
#[derive(Clone, Debug, Serialize)]
pub struct Chunk {
    pub loc: Loc,
    pub text: String,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct TexDoc {
    /// Workspace-relative paths; index 0 is the root file.
    pub files: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub class: Option<String>,
    pub packages: Vec<String>,
    pub title: String,
    pub authors: Vec<String>,
    pub abstract_text: String,
    pub sections: Vec<Section>,
    pub statements: Vec<Statement>,
    pub labels: Vec<Label>,
    /// The works the document lists, in the order and with the labels its
    /// style gives them: those it cites, and all that it writes out itself.
    pub bibliography: Vec<BibItem>,
    pub bib_files: Vec<String>,
    /// The files of `bib_files` that are there, whole.
    #[serde(skip)]
    pub bibs: Vec<Arc<Bib>>,
    /// Every key cited, in order of first use.
    pub cited: Vec<String>,
    /// Those of them that the bibliography does not have.
    pub missing: Vec<String>,
    pub diagnostics: Vec<Diagnostic>,
    pub words: usize,
    /// The root has `\begin{document}`.
    pub has_document: bool,
    #[serde(skip)]
    pub chunks: Vec<Chunk>,
    #[serde(skip)]
    pub macros: HashMap<String, Macro>,
}

pub fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// The canonical kind for a theorem title or environment name.
pub fn canonical_kind(word: &str) -> Option<&'static str> {
    let w = word.trim().trim_end_matches(['.', '*']).to_ascii_lowercase();
    Some(match w.as_str() {
        "theorem" | "thm" | "theo" | "maintheorem" | "mainthm" | "informaltheorem" | "itheorem" => "theorem",
        "lemma" | "lem" | "lemm" | "sublemma" => "lemma",
        "definition" | "defn" | "def" | "dfn" | "defi" => "definition",
        "corollary" | "cor" | "coro" | "corol" => "corollary",
        "proposition" | "prop" | "propo" => "proposition",
        "claim" | "clm" | "subclaim" => "claim",
        "conjecture" | "conj" => "conjecture",
        "assumption" | "assump" | "asm" | "ass" | "hypothesis" => "assumption",
        "construction" | "constr" | "cons" | "scheme" => "construction",
        "remark" | "rem" | "rmk" | "note" => "remark",
        "example" | "ex" | "exmp" | "exa" => "example",
        "fact" => "fact",
        "observation" | "obs" => "observation",
        "notation" => "notation",
        "problem" | "prob" | "openproblem" | "question" => "problem",
        "protocol" | "proto" => "protocol",
        "game" => "game",
        "experiment" | "expt" => "experiment",
        "hybrid" | "hyb" => "hybrid",
        "algorithm" | "algo" => "algorithm",
        _ => return None,
    })
}

fn kind_of_title(title: &str) -> Option<&'static str> {
    title.split_whitespace().rev().find_map(canonical_kind)
}

// ------------------------------------------------------------------ flatten

#[derive(Debug)]
struct Seg {
    flat: usize,
    len: usize,
    file: u32,
    at: usize,
}

/// The root file with every included file spliced in.
#[derive(Debug)]
pub struct Flat {
    pub text: String,
    pub files: Vec<String>,
    segs: Vec<Seg>,
    lines: Vec<LineIndex>,
}

/// Joins a directory and a relative path, resolving `.` and `..`; `None`
/// when the result would leave the workspace.
pub fn join_path(dir: &str, rel: &str) -> Option<String> {
    let mut parts: Vec<&str> =
        if rel.starts_with('/') { Vec::new() } else { dir.split('/').filter(|p| !p.is_empty()).collect() };
    for p in rel.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            other => parts.push(other),
        }
    }
    Some(parts.join("/"))
}

pub fn dir_of(path: &str) -> &str {
    path.rsplit_once('/').map(|(d, _)| d).unwrap_or("")
}

static DOC_BODY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^[^%\n]*?\\begin\s*\{document\}").expect("valid regex"));

impl Flat {
    pub fn build(root: &str, text: &str, load: &Loader<'_>) -> Flat {
        let mut f = Flat {
            text: String::with_capacity(text.len() + 1024),
            files: vec![root.to_string()],
            segs: Vec::new(),
            lines: vec![LineIndex::new(text)],
        };
        let mut stack = vec![root.to_string()];
        f.expand(0, text, 0..text.len(), dir_of(root), load, &mut stack);
        f
    }

    fn flush(&mut self, file: u32, text: &str, range: Range<usize>) {
        if range.start >= range.end {
            return;
        }
        self.segs.push(Seg { flat: self.text.len(), len: range.len(), file, at: range.start });
        self.text.push_str(&text[range]);
    }

    fn expand(
        &mut self,
        file: u32,
        text: &str,
        range: Range<usize>,
        root_dir: &str,
        load: &Loader<'_>,
        stack: &mut Vec<String>,
    ) {
        let toks = lex(&text[range.clone()]);
        let base = range.start;
        let mut last = range.start;
        let mut i = 0;
        while i < toks.len() {
            let Kind::Cmd(name) = toks[i].kind else {
                i += 1;
                continue;
            };
            let sub = &text[base..range.end];
            let (rel_dir, arg_at) = match name {
                "input" | "include" | "subfile" | "subfileinclude" => (String::new(), i + 1),
                "import" | "subimport" | "includefrom" | "inputfrom" => match read_group(&toks, i + 1) {
                    Some((r, next)) => (source(sub, &toks, &r).trim().to_string(), next),
                    None => {
                        i += 1;
                        continue;
                    }
                },
                _ => {
                    i += 1;
                    continue;
                }
            };
            let Some((r, next)) = read_group(&toks, arg_at) else {
                i += 1;
                continue;
            };
            let arg = source(sub, &toks, &r).trim();
            let own_dir = dir_of(&self.files[file as usize]).to_string();
            let from = if name.starts_with("sub") { own_dir.as_str() } else { root_dir };
            let wanted =
                if rel_dir.is_empty() { arg.to_string() } else { format!("{}/{arg}", rel_dir.trim_end_matches('/')) };
            let has_ext = wanted.rsplit('/').next().is_some_and(|f| f.contains('.'));
            let candidates: Vec<String> =
                if has_ext { vec![wanted.clone()] } else { vec![format!("{wanted}.tex"), wanted.clone()] };
            let loaded = candidates
                .iter()
                .filter_map(|c| join_path(from, c))
                .find_map(|p| if stack.contains(&p) { None } else { load(&p).map(|t| (p, t)) });
            let cmd_start = base + toks[i].start;
            let cmd_end = base + toks[next - 1].end;
            if let Some((path, content)) = loaded
                && stack.len() < 24
            {
                self.flush(file, text, last..cmd_start);
                let idx = self.files.len() as u32;
                self.files.push(path.clone());
                self.lines.push(LineIndex::new(&content));
                // A subfile or standalone document contributes its body only.
                let body = match DOC_BODY.find(&content) {
                    Some(m) => {
                        let end = content.rfind("\\end{document}").filter(|e| *e > m.end()).unwrap_or(content.len());
                        m.end()..end
                    }
                    None => 0..content.len(),
                };
                stack.push(path);
                self.expand(idx, &content, body, root_dir, load, stack);
                stack.pop();
                // Keep the files apart, attributed to the include command.
                self.segs.push(Seg { flat: self.text.len(), len: 1, file, at: cmd_start });
                self.text.push('\n');
                last = cmd_end;
            }
            i = next;
        }
        self.flush(file, text, last..range.end);
    }

    /// The file and 1-based line of an offset into [`Flat::text`].
    pub fn locate(&self, offset: usize) -> (u32, u32) {
        let k = match self.segs.binary_search_by(|s| s.flat.cmp(&offset)) {
            Ok(k) => k,
            Err(0) => return (0, 1),
            Err(k) => k - 1,
        };
        let s = &self.segs[k];
        let within = (offset - s.flat).min(s.len);
        (s.file, self.lines[s.file as usize].line(s.at + within))
    }

    fn loc(&self, start: usize, end: usize) -> Loc {
        let (file, line) = self.locate(start);
        let (efile, eline) = self.locate(end.max(start));
        Loc { file, line, end_line: if efile == file { eline.max(line) } else { line } }
    }
}

// -------------------------------------------------------------------- parse

#[derive(Clone)]
struct ThmDecl {
    title: String,
    counter: String,
    numbered: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Owner {
    Stmt(usize),
    Proof(usize),
}

struct OpenEnv {
    name: String,
    /// Token index of `\begin`.
    tok: usize,
    /// First token of the content.
    content: usize,
    stmt: Option<usize>,
    proof: Option<usize>,
    /// For numbered displayed mathematics: the equation number of the
    /// current row, and whether the row is numbered.
    eq: Option<(u32, bool, bool)>,
    /// Counter for figures, tables and algorithms.
    float: Option<(&'static str, u32)>,
    item: u32,
}

struct StmtBuild {
    env: String,
    kind: String,
    number: String,
    title: Option<Range<usize>>,
    label: Option<String>,
    section: Option<String>,
    start: usize,
    end: usize,
    content: Range<usize>,
    refs: Vec<String>,
    cites: Vec<String>,
}

struct ProofBuild {
    start: usize,
    end: usize,
    content: Range<usize>,
    opt: Option<Range<usize>>,
    target: Option<usize>,
    refs: Vec<String>,
    cites: Vec<String>,
}

struct RefUse {
    label: String,
    at: usize,
}

static PROOF_OF: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(theorem|lemma|claim|corollary|proposition)\s+([A-Z]?\d+(?:\.\d+)*)").expect("valid regex")
});

const DEFAULT_ENVS: &[&str] = &[
    "theorem",
    "thm",
    "lemma",
    "lem",
    "definition",
    "defn",
    "corollary",
    "cor",
    "proposition",
    "prop",
    "claim",
    "conjecture",
    "assumption",
    "construction",
    "remark",
    "example",
    "fact",
    "observation",
    "notation",
    "problem",
    "protocol",
    "game",
    "experiment",
    "hybrid",
];

fn is_proof_env(name: &str) -> bool {
    matches!(name.trim_end_matches('*'), "proof" | "Proof" | "proofsketch" | "sketch" | "IEEEproof" | "proofof")
}

fn section_level(name: &str) -> Option<u8> {
    Some(match name.trim_end_matches('*') {
        "part" | "chapter" => 0,
        "section" => 1,
        "subsection" => 2,
        "subsubsection" => 3,
        "paragraph" | "subparagraph" => 4,
        _ => return None,
    })
}

fn alpha(n: u32) -> String {
    if (1..=26).contains(&n) { ((b'A' + (n - 1) as u8) as char).to_string() } else { n.to_string() }
}

impl TexDoc {
    /// Every work the document can cite: those it writes out itself and
    /// those of its files.
    pub fn work(&self, key: &str) -> Option<&BibItem> {
        self.bibliography.iter().find(|i| i.key == key).or_else(|| self.bibs.iter().find_map(|b| b.get(key)))
    }

    /// The works written out in the document itself.
    pub fn written_out(&self) -> impl Iterator<Item = &BibItem> {
        self.bibliography.iter().filter(|i| i.line == 0)
    }
}

/// Reads `root` (and what it includes) into a [`TexDoc`].
pub fn parse(root: &str, text: &str, load: &Loader<'_>) -> TexDoc {
    parse_with(root, text, load, &|path| load(path).map(|t| Arc::new(Bib::read(&t))))
}

/// The same, with `.bib` files from `shelf`, which may have read them
/// before: those of a whole field are large.
pub fn parse_with(root: &str, text: &str, load: &Loader<'_>, shelf: &Shelf<'_>) -> TexDoc {
    let flat = Flat::build(root, text, load);
    let src = flat.text.as_str();
    let toks = lex(src);
    let n = toks.len();

    let mut doc = TexDoc { files: flat.files.clone(), ..TexDoc::default() };
    let mut decls: HashMap<String, ThmDecl> = HashMap::new();
    let mut within: HashMap<String, u8> = HashMap::new();
    let mut counters: HashMap<String, u32> = HashMap::new();
    let mut sec = [0u32; 4];
    let mut sec_number = String::new();
    let mut appendix = false;
    let mut title: Option<Range<usize>> = None;
    let mut authors: Vec<Range<usize>> = Vec::new();
    let mut abstract_r: Option<Range<usize>> = None;
    let mut body: Range<usize> = 0..n;
    let mut envs: Vec<OpenEnv> = Vec::new();
    let mut owners: Vec<Owner> = Vec::new();
    let mut stmts: Vec<StmtBuild> = Vec::new();
    let mut proofs: Vec<ProofBuild> = Vec::new();
    let mut has_proof: Vec<bool> = Vec::new();
    let mut last_provable: Option<usize> = None;
    let mut labels: BTreeMap<String, Label> = BTreeMap::new();
    let mut label_order: Vec<String> = Vec::new();
    let mut ref_uses: Vec<RefUse> = Vec::new();
    let mut cite_uses: Vec<(Vec<String>, usize)> = Vec::new();
    let mut sections: Vec<(Section, Range<usize>)> = Vec::new();
    let mut bib_items: Vec<(BibItem, Range<usize>)> = Vec::new();
    let mut bib_style: Option<String> = None;
    let mut options: HashMap<String, String> = HashMap::new();
    let mut eq_counter = 0u32;
    let mut floats: HashMap<&'static str, u32> = HashMap::new();
    let mut brace_depth: i64 = 0;
    let mut diags: Vec<Diagnostic> = Vec::new();
    let mut in_bib: Option<usize> = None;

    let diag = |diags: &mut Vec<Diagnostic>, severity: Severity, code: &'static str, message: String, at: usize| {
        diags.push(Diagnostic { severity, code, message, loc: flat.loc(at, at) });
    };

    let mut i = 0;
    while i < n {
        let t = toks[i];
        match t.kind {
            Kind::Open => brace_depth += 1,
            Kind::Close => {
                brace_depth -= 1;
                if brace_depth < 0 {
                    diag(&mut diags, Severity::Error, "brace", "Unmatched `}`".into(), t.start);
                    brace_depth = 0;
                }
            }
            Kind::Cmd(name) => {
                let bare = name.trim_end_matches('*');
                match bare {
                    "documentclass" => {
                        let k = read_optional(&toks, i + 1).map(|(_, x)| x).unwrap_or(i + 1);
                        if let Some((r, _)) = read_group(&toks, k) {
                            doc.class = Some(source(src, &toks, &r).trim().to_string());
                        }
                    }
                    "usepackage" | "RequirePackage" => {
                        let given = read_optional(&toks, i + 1);
                        let k = given.as_ref().map(|(_, x)| *x).unwrap_or(i + 1);
                        if let Some((r, _)) = read_group(&toks, k) {
                            let given = given.map(|(o, _)| source(src, &toks, &o).to_string()).unwrap_or_default();
                            for p in source(src, &toks, &r).split(',').map(str::trim).filter(|p| !p.is_empty()) {
                                doc.packages.push(p.to_string());
                                options.insert(p.to_string(), given.clone());
                            }
                        }
                    }
                    "title" => {
                        let k = read_optional(&toks, i + 1).map(|(_, x)| x).unwrap_or(i + 1);
                        if let Some((r, _)) = read_group(&toks, k) {
                            title = Some(r);
                        }
                    }
                    "author" => {
                        let k = read_optional(&toks, i + 1).map(|(_, x)| x).unwrap_or(i + 1);
                        if let Some((r, _)) = read_group(&toks, k) {
                            authors.push(r);
                        }
                    }
                    "abstract" => {
                        if let Some((r, _)) = read_group(&toks, i + 1)
                            && abstract_r.is_none()
                        {
                            abstract_r = Some(r);
                        }
                    }
                    "appendix" => {
                        appendix = true;
                        sec = [0; 4];
                    }
                    "numberwithin" => {
                        if let (Some((a, k)), true) = (read_group(&toks, i + 1), true)
                            && let Some((b, _)) = read_group(&toks, k)
                            && let Some(level) = section_level(source(src, &toks, &b).trim())
                        {
                            within.insert(source(src, &toks, &a).trim().to_string(), level);
                        }
                    }
                    "newtheorem" | "spnewtheorem" | "newmdtheoremenv" => {
                        let mut k = i + 1;
                        if bare == "newmdtheoremenv"
                            && let Some((_, x)) = read_optional(&toks, k)
                        {
                            k = x;
                        }
                        if let Some((env_r, k1)) = read_group(&toks, k) {
                            let env = source(src, &toks, &env_r).trim().to_string();
                            let (shared, k2) = match read_optional(&toks, k1) {
                                Some((r, x)) => (Some(source(src, &toks, &r).trim().to_string()), x),
                                None => (None, k1),
                            };
                            if let Some((title_r, k3)) = read_group(&toks, k2) {
                                let title = detex_tokens(src, &toks, title_r, &Context::default());
                                let numbered = !name.ends_with('*');
                                let counter = match &shared {
                                    Some(s) => decls.get(s).map(|d| d.counter.clone()).unwrap_or_else(|| s.clone()),
                                    None => env.clone(),
                                };
                                if let Some((r, _)) = read_optional(&toks, k3)
                                    && let Some(level) = section_level(source(src, &toks, &r).trim())
                                {
                                    within.insert(counter.clone(), level);
                                }
                                decls.insert(env, ThmDecl { title, counter, numbered });
                            }
                        }
                    }
                    "declaretheorem" => {
                        let (opts, k) = match read_optional(&toks, i + 1) {
                            Some((r, x)) => (source(src, &toks, &r).to_string(), x),
                            None => (String::new(), i + 1),
                        };
                        if let Some((env_r, k1)) = read_group(&toks, k) {
                            let opts = match read_optional(&toks, k1) {
                                Some((r, _)) => format!("{opts},{}", source(src, &toks, &r)),
                                None => opts,
                            };
                            let opt = |key: &str| {
                                opts.split(',').find_map(|kv| {
                                    let (a, b) = kv.split_once('=')?;
                                    (a.trim() == key).then(|| b.trim().trim_matches(['{', '}']).to_string())
                                })
                            };
                            for env in source(src, &toks, &env_r).split(',').map(str::trim).filter(|e| !e.is_empty()) {
                                let title = opt("name").or_else(|| opt("title")).unwrap_or_else(|| capitalize(env));
                                let shared =
                                    opt("sibling").or_else(|| opt("sharenumber")).or_else(|| opt("numberlike"));
                                let counter = match &shared {
                                    Some(s) => decls.get(s).map(|d| d.counter.clone()).unwrap_or_else(|| s.clone()),
                                    None => env.to_string(),
                                };
                                if let Some(w) = opt("numberwithin").or_else(|| opt("within"))
                                    && let Some(level) = section_level(&w)
                                {
                                    within.insert(counter.clone(), level);
                                }
                                let numbered = opt("numbered").is_none_or(|v| v != "no");
                                decls.insert(env.to_string(), ThmDecl { title, counter, numbered });
                            }
                        }
                    }
                    "newcommand" | "renewcommand" | "providecommand" | "DeclareRobustCommand" => {
                        if let Some((name_r, k1)) = read_arg(&toks, i + 1)
                            && let Some(mname) = macro_name(source(src, &toks, &name_r))
                        {
                            let (params, k2) = match read_optional(&toks, k1) {
                                Some((r, x)) => (source(src, &toks, &r).trim().parse::<u8>().unwrap_or(0), x),
                                None => (0, k1),
                            };
                            let (default, k3) = match read_optional(&toks, k2) {
                                Some((r, x)) if params > 0 => (Some(source(src, &toks, &r).to_string()), x),
                                _ => (None, k2),
                            };
                            if let Some((body_r, k4)) = read_arg(&toks, k3) {
                                let body = source(src, &toks, &body_r).to_string();
                                doc.macros.insert(mname, Macro { params: params.min(9), default, body });
                                i = k4;
                                continue;
                            }
                        }
                    }
                    "def" | "gdef" | "edef" | "xdef" => {
                        if let Some(Kind::Cmd(mname)) = toks.get(i + 1).map(|t| t.kind) {
                            let mut k = i + 2;
                            let mut params = 0u8;
                            while k < n && toks[k].kind != Kind::Open {
                                if let Kind::Text(s) = toks[k].kind {
                                    params = params.max(s.matches('#').count() as u8);
                                } else if toks[k].kind == Kind::Par {
                                    break;
                                }
                                k += 1;
                            }
                            if let Some((body_r, k2)) = read_group(&toks, k) {
                                let body = source(src, &toks, &body_r).to_string();
                                doc.macros
                                    .insert(mname.to_string(), Macro { params: params.min(9), default: None, body });
                                i = k2;
                                continue;
                            }
                        }
                    }
                    "DeclareMathOperator" => {
                        if let Some((name_r, k1)) = read_arg(&toks, i + 1)
                            && let Some(mname) = macro_name(source(src, &toks, &name_r))
                            && let Some((body_r, k2)) = read_group(&toks, k1)
                        {
                            let body = format!("\\operatorname{{{}}}", source(src, &toks, &body_r));
                            doc.macros.insert(mname, Macro { params: 0, default: None, body });
                            i = k2;
                            continue;
                        }
                    }
                    "DeclarePairedDelimiter" => {
                        if let Some((name_r, k1)) = read_arg(&toks, i + 1)
                            && let Some(mname) = macro_name(source(src, &toks, &name_r))
                            && let Some((l, k2)) = read_arg(&toks, k1)
                            && let Some((r, k3)) = read_arg(&toks, k2)
                        {
                            let body = format!("{} #1 {}", source(src, &toks, &l), source(src, &toks, &r));
                            doc.macros.insert(mname, Macro { params: 1, default: None, body });
                            i = k3;
                            continue;
                        }
                    }
                    "NewDocumentCommand" | "RenewDocumentCommand" | "ProvideDocumentCommand" => {
                        if let Some((name_r, k1)) = read_arg(&toks, i + 1)
                            && let Some(mname) = macro_name(source(src, &toks, &name_r))
                            && let Some((spec_r, k2)) = read_group(&toks, k1)
                            && let Some((body_r, k3)) = read_group(&toks, k2)
                        {
                            let spec = source(src, &toks, &spec_r);
                            let params = spec.chars().filter(|c| matches!(c, 'm' | 'o' | 'O' | 'v')).count() as u8;
                            let default = spec.trim_start().starts_with(['o', 'O']).then(String::new);
                            let body = source(src, &toks, &body_r).to_string();
                            doc.macros.insert(mname, Macro { params: params.min(9), default, body });
                            i = k3;
                            continue;
                        }
                    }
                    "let" => {
                        if let (Some(Kind::Cmd(a)), Some(Kind::Cmd(b))) =
                            (toks.get(i + 1).map(|t| t.kind), toks.get(skip_eq(&toks, i + 2)).map(|t| t.kind))
                        {
                            let m = doc.macros.get(b).cloned().unwrap_or(Macro {
                                params: 0,
                                default: None,
                                body: format!("\\{b}"),
                            });
                            if a != b {
                                doc.macros.insert(a.to_string(), m);
                            }
                        }
                    }
                    "begin" => {
                        let Some((r, mut next)) = read_group(&toks, i + 1) else {
                            i += 1;
                            continue;
                        };
                        let mut env = source(src, &toks, &r).trim().to_string();
                        let mut open = OpenEnv {
                            name: env.clone(),
                            tok: i,
                            content: next,
                            stmt: None,
                            proof: None,
                            eq: None,
                            float: None,
                            item: 0,
                        };
                        let mut restated_title: Option<Range<usize>> = None;
                        if env == "restatable" || env == "restatable*" {
                            // \begin{restatable}[title]{theorem}{name}
                            if let Some((tr, x)) = read_optional(&toks, next) {
                                restated_title = Some(tr);
                                next = x;
                            }
                            if let Some((kr, x)) = read_group(&toks, next) {
                                env = source(src, &toks, &kr).trim().to_string();
                                next = x;
                                if let Some((_, x2)) = read_group(&toks, next) {
                                    next = x2;
                                }
                            }
                        }
                        if env == "document" {
                            doc.has_document = true;
                            body.start = next;
                        } else if env == "abstract" {
                            // Closed below.
                        } else if env == "thebibliography" {
                            if let Some((_, x)) = read_group(&toks, next) {
                                next = x;
                            }
                            in_bib = Some(next);
                        } else if is_proof_env(&env) {
                            let opt = read_optional(&toks, next).map(|(r, x)| {
                                next = x;
                                r
                            });
                            let target = match last_provable {
                                Some(s) if opt.is_none() && !has_proof[s] => {
                                    has_proof[s] = true;
                                    Some(s)
                                }
                                _ => None,
                            };
                            open.proof = Some(proofs.len());
                            owners.push(Owner::Proof(proofs.len()));
                            proofs.push(ProofBuild {
                                start: t.start,
                                end: t.end,
                                content: next..next,
                                opt,
                                target,
                                refs: Vec::new(),
                                cites: Vec::new(),
                            });
                        } else if let Some(decl) = statement_decl(&decls, &env) {
                            let stmt_title = restated_title.or_else(|| {
                                read_optional(&toks, next).map(|(r, x)| {
                                    next = x;
                                    r
                                })
                            });
                            let kind = kind_of_title(&decl.title)
                                .or_else(|| canonical_kind(&env))
                                .unwrap_or("remark")
                                .to_string();
                            let number = if decl.numbered && !open.name.ends_with('*') {
                                let c = counters.entry(decl.counter.clone()).or_insert(0);
                                *c += 1;
                                match within.get(&decl.counter) {
                                    Some(&level) => {
                                        let prefix = section_prefix(&sec, level, appendix);
                                        if prefix.is_empty() { c.to_string() } else { format!("{prefix}.{c}") }
                                    }
                                    None => c.to_string(),
                                }
                            } else {
                                String::new()
                            };
                            open.stmt = Some(stmts.len());
                            owners.push(Owner::Stmt(stmts.len()));
                            stmts.push(StmtBuild {
                                env: env.clone(),
                                kind,
                                number,
                                title: stmt_title,
                                label: None,
                                section: (!sec_number.is_empty()).then(|| sec_number.clone()),
                                start: t.start,
                                end: t.end,
                                content: next..next,
                                refs: Vec::new(),
                                cites: Vec::new(),
                            });
                            has_proof.push(false);
                        } else if is_math_env(&env) {
                            let numbered = !env.ends_with('*')
                                && matches!(
                                    env.as_str(),
                                    "equation" | "align" | "gather" | "multline" | "eqnarray" | "flalign" | "alignat"
                                );
                            if numbered {
                                eq_counter += 1;
                                let rows = !matches!(env.as_str(), "equation" | "multline");
                                open.eq = Some((eq_counter, true, rows));
                            }
                        } else {
                            let float = match env.trim_end_matches('*') {
                                "figure" | "wrapfigure" => Some("figure"),
                                "table" => Some("table"),
                                "algorithm" | "algorithm2e" => Some("algorithm"),
                                _ => None,
                            };
                            if let Some(f) = float {
                                let c = floats.entry(f).or_insert(0);
                                *c += 1;
                                open.float = Some((f, *c));
                            }
                        }
                        open.content = next;
                        if let Some(p) = open.proof {
                            proofs[p].content = next..next;
                        }
                        if let Some(s) = open.stmt {
                            stmts[s].content = next..next;
                        }
                        envs.push(open);
                        i = next;
                        continue;
                    }
                    "end" => {
                        let Some((r, next)) = read_group(&toks, i + 1) else {
                            i += 1;
                            continue;
                        };
                        let env = source(src, &toks, &r).trim().to_string();
                        if env == "document" {
                            body.end = i;
                            // Whatever follows is ignored by TeX.
                            for e in envs.iter().filter(|e| e.name != "document") {
                                diag(
                                    &mut diags,
                                    Severity::Error,
                                    "env",
                                    format!("`\\begin{{{}}}` is never closed", e.name),
                                    toks[e.tok].start,
                                );
                            }
                            envs.clear();
                            break;
                        }
                        match envs.iter().rposition(|e| e.name == env) {
                            Some(pos) => {
                                // Environments opened inside and left open.
                                for e in envs.drain(pos + 1..).collect::<Vec<_>>() {
                                    diag(
                                        &mut diags,
                                        Severity::Error,
                                        "env",
                                        format!("`\\begin{{{}}}` is closed by `\\end{{{env}}}`", e.name),
                                        toks[e.tok].start,
                                    );
                                    if e.stmt.is_some() || e.proof.is_some() {
                                        owners.pop();
                                    }
                                }
                                let e = envs.pop().expect("position exists");
                                if let Some(s) = e.stmt {
                                    stmts[s].content.end = i;
                                    stmts[s].end = toks[next - 1].end;
                                    owners.pop();
                                    if matches!(
                                        stmts[s].kind.as_str(),
                                        "theorem" | "lemma" | "corollary" | "proposition" | "claim"
                                    ) {
                                        last_provable = Some(s);
                                    }
                                } else if let Some(p) = e.proof {
                                    proofs[p].content.end = i;
                                    proofs[p].end = toks[next - 1].end;
                                    owners.pop();
                                } else if env == "abstract" && abstract_r.is_none() {
                                    abstract_r = Some(e.content..i);
                                } else if env == "thebibliography" {
                                    close_bibitem(&mut bib_items, i);
                                    in_bib = None;
                                } else if let Some((num, numbered, _)) = e.eq
                                    && !numbered
                                    && num == eq_counter
                                {
                                    eq_counter -= 1;
                                }
                            }
                            None => diag(
                                &mut diags,
                                Severity::Error,
                                "env",
                                format!("`\\end{{{env}}}` without `\\begin{{{env}}}`"),
                                t.start,
                            ),
                        }
                        i = next;
                        continue;
                    }
                    "\\" => {
                        if let Some(e) = envs.last_mut()
                            && let Some((num, numbered, true)) = e.eq
                        {
                            if !numbered && num == eq_counter {
                                eq_counter -= 1;
                            }
                            eq_counter += 1;
                            e.eq = Some((eq_counter, true, true));
                        }
                    }
                    "nonumber" | "notag" => {
                        if let Some(e) = envs.last_mut()
                            && let Some((num, _, rows)) = e.eq
                        {
                            e.eq = Some((num, false, rows));
                        }
                    }
                    "item" => {
                        if let Some(e) = envs.iter_mut().rev().find(|e| e.name == "enumerate") {
                            e.item += 1;
                        }
                    }
                    "label" => {
                        if let Some((r, next)) = read_group(&toks, i + 1) {
                            let lname = source(src, &toks, &r).trim().to_string();
                            let loc = flat.loc(t.start, t.start);
                            let mut label = Label {
                                name: lname.clone(),
                                kind: String::new(),
                                number: String::new(),
                                statement: None,
                                loc,
                            };
                            let mut target_stmt = None;
                            let mut found = false;
                            for e in envs.iter().rev() {
                                if let Some((num, _, _)) = e.eq {
                                    label.kind = "equation".into();
                                    label.number = match within.get("equation") {
                                        Some(&level) => {
                                            let p = section_prefix(&sec, level, appendix);
                                            if p.is_empty() { num.to_string() } else { format!("{p}.{num}") }
                                        }
                                        None => num.to_string(),
                                    };
                                    found = true;
                                } else if let Some(s) = e.stmt {
                                    label.kind = stmts[s].kind.clone();
                                    label.number = stmts[s].number.clone();
                                    target_stmt = Some(s);
                                    found = true;
                                } else if let Some((f, c)) = e.float {
                                    label.kind = f.into();
                                    label.number = c.to_string();
                                    found = true;
                                } else if e.name == "enumerate" && e.item > 0 {
                                    label.kind = "item".into();
                                    label.number = e.item.to_string();
                                    found = true;
                                }
                                if found {
                                    break;
                                }
                            }
                            if !found {
                                label.kind =
                                    if appendix && !sec_number.is_empty() { "appendix" } else { "section" }.into();
                                label.number = sec_number.clone();
                                if let Some((s, _)) = sections.last_mut()
                                    && s.label.is_none()
                                    && s.number == sec_number
                                {
                                    s.label = Some(lname.clone());
                                }
                            }
                            if let Some(s) = target_stmt
                                && stmts[s].label.is_none()
                            {
                                stmts[s].label = Some(lname.clone());
                            }
                            // The statement id is filled in once ids exist.
                            label.statement = target_stmt.map(|s| s.to_string());
                            match labels.entry(lname.clone()) {
                                std::collections::btree_map::Entry::Occupied(_) => diag(
                                    &mut diags,
                                    Severity::Warning,
                                    "label",
                                    format!("Label `{lname}` is defined more than once"),
                                    t.start,
                                ),
                                std::collections::btree_map::Entry::Vacant(v) => {
                                    label_order.push(lname);
                                    v.insert(label);
                                }
                            }
                            i = next;
                            continue;
                        }
                    }
                    "bibliography" | "addbibresource" | "addglobalbib" => {
                        let k = read_optional(&toks, i + 1).map(|(_, x)| x).unwrap_or(i + 1);
                        if let Some((r, _)) = read_group(&toks, k) {
                            for f in source(src, &toks, &r).split(',').map(str::trim).filter(|f| !f.is_empty()) {
                                let f = if f.ends_with(".bib") { f.to_string() } else { format!("{f}.bib") };
                                if !doc.bib_files.contains(&f) {
                                    doc.bib_files.push(f);
                                }
                            }
                        }
                    }
                    "bibliographystyle" => {
                        if let Some((r, _)) = read_group(&toks, i + 1) {
                            bib_style = Some(source(src, &toks, &r).trim().to_string());
                        }
                    }
                    "bibitem" => {
                        if in_bib.is_some() {
                            close_bibitem(&mut bib_items, i);
                            let given = read_optional(&toks, i + 1);
                            let k = given.as_ref().map(|(_, x)| *x).unwrap_or(i + 1);
                            if let Some((r, next)) = read_group(&toks, k) {
                                let label = match given {
                                    // natbib: "Naor(1991)Naor", the short names, the year, all names.
                                    Some((o, _)) => {
                                        let own = detex_tokens(src, &toks, o, &Context::default());
                                        match own.split_once('(').and_then(|(who, x)| Some((who, x.split_once(')')?.0)))
                                        {
                                            Some((who, year)) => format!("{}, {year}", who.trim()),
                                            None => own,
                                        }
                                    }
                                    None => (bib_items.len() + 1).to_string(),
                                };
                                let key = source(src, &toks, &r).trim().to_string();
                                bib_items.push((BibItem { key, label, ..BibItem::default() }, next..next));
                                i = next;
                                continue;
                            }
                        }
                    }
                    _ => {
                        if let Some(level) = section_level(name) {
                            let k = read_optional(&toks, i + 1).map(|(_, x)| x).unwrap_or(i + 1);
                            if let Some((r, next)) = read_group(&toks, k) {
                                let numbered = !name.ends_with('*') && level <= 3;
                                if numbered {
                                    let li = level.max(1) as usize - 1;
                                    if level == 0 {
                                        sec = [0; 4];
                                    } else {
                                        sec[li] += 1;
                                        for s in sec.iter_mut().skip(li + 1) {
                                            *s = 0;
                                        }
                                    }
                                    for (c, &w) in &within {
                                        if w >= level
                                            && let Some(v) = counters.get_mut(c)
                                        {
                                            *v = 0;
                                        }
                                    }
                                    if within.get("equation").is_some_and(|&w| w >= level) {
                                        eq_counter = 0;
                                    }
                                    sec_number = section_prefix(&sec, level.max(1), appendix);
                                }
                                let number = if numbered { sec_number.clone() } else { String::new() };
                                sections.push((
                                    Section {
                                        level,
                                        number,
                                        title: String::new(),
                                        label: None,
                                        loc: flat.loc(t.start, toks[next - 1].end),
                                    },
                                    r,
                                ));
                                i = next;
                                continue;
                            }
                        } else if is_ref_command(name) {
                            if let Some((r, next)) = read_group(&toks, i + 1) {
                                for l in source(src, &toks, &r).split(',').map(str::trim).filter(|l| !l.is_empty()) {
                                    ref_uses.push(RefUse { label: l.to_string(), at: t.start });
                                    match owners.last() {
                                        Some(Owner::Stmt(s)) => stmts[*s].refs.push(l.to_string()),
                                        Some(Owner::Proof(p)) => proofs[*p].refs.push(l.to_string()),
                                        None => {}
                                    }
                                }
                                i = next;
                                continue;
                            }
                        } else if is_cite_command(name) || bare == "nocite" {
                            let mut k = i + 1;
                            while let Some((_, x)) = read_optional(&toks, k) {
                                k = x;
                            }
                            if let Some((r, next)) = read_group(&toks, k) {
                                let keys: Vec<String> = source(src, &toks, &r)
                                    .split(',')
                                    .map(|k| k.trim().to_string())
                                    .filter(|k| !k.is_empty())
                                    .collect();
                                match owners.last() {
                                    _ if bare == "nocite" => {}
                                    Some(Owner::Stmt(s)) => stmts[*s].cites.extend(keys.iter().cloned()),
                                    Some(Owner::Proof(p)) => proofs[*p].cites.extend(keys.iter().cloned()),
                                    None => {}
                                }
                                cite_uses.push((keys, t.start));
                                i = next;
                                continue;
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }

    for e in envs.iter().filter(|e| e.name != "document") {
        diag(&mut diags, Severity::Error, "env", format!("`\\begin{{{}}}` is never closed", e.name), toks[e.tok].start);
        if let Some(s) = e.stmt {
            stmts[s].content.end = body.end;
            stmts[s].end = src.len();
        }
        if let Some(p) = e.proof {
            proofs[p].content.end = body.end;
            proofs[p].end = src.len();
        }
    }
    if brace_depth > 0 {
        diags.push(Diagnostic {
            severity: Severity::Error,
            code: "brace",
            message: format!("{brace_depth} unclosed `{{`"),
            loc: flat.loc(src.len(), src.len()),
        });
    }

    // ---------------------------------------------------------- statement ids
    let mut seen: HashSet<String> = HashSet::new();
    let mut unnumbered = 0u32;
    let ids: Vec<String> = stmts
        .iter()
        .map(|s| {
            let mut id = if s.number.is_empty() {
                unnumbered += 1;
                format!("{}-u{unnumbered}", s.kind)
            } else {
                format!("{}-{}", s.kind, s.number)
            };
            while !seen.insert(id.clone()) {
                id.push('\'');
            }
            id
        })
        .collect();
    for l in labels.values_mut() {
        l.statement = l.statement.as_ref().and_then(|s| s.parse::<usize>().ok()).map(|s| ids[s].clone());
    }

    let ctx = Context {
        macros: doc.macros.clone(),
        labels: labels
            .iter()
            .map(|(k, l)| {
                let word = match l.kind.as_str() {
                    "" => String::new(),
                    k => capitalize(k),
                };
                (k.clone(), LabelText { word, number: l.number.clone() })
            })
            .collect(),
    };

    // --------------------------------------------------------------- headers
    if let Some(r) = title {
        doc.title = detex_tokens(src, &toks, r, &ctx).lines().next().unwrap_or("").trim().to_string();
    }
    for r in authors {
        let raw = source(src, &toks, &r).replace("\\and", "\u{1f}").replace("\\AND", "\u{1f}");
        for part in raw.split('\u{1f}') {
            let name = crate::detex::detex(part, &ctx);
            let name = name.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
            let name = name.trim_end_matches(|c: char| c.is_ascii_digit() || c == ',' || c == '*' || c == ' ');
            if !name.is_empty() && name.len() < 80 {
                doc.authors.push(name.to_string());
            }
        }
    }
    if let Some(r) = abstract_r {
        doc.abstract_text = detex_tokens(src, &toks, r, &ctx);
    }
    doc.sections = sections
        .into_iter()
        .map(|(mut s, r)| {
            s.title = detex_tokens(src, &toks, r, &ctx).replace('\n', " ");
            s
        })
        .collect();

    // ------------------------------------------------------------ statements
    let stmt_of_label = |l: &str| labels.get(l).and_then(|x| x.statement.clone());
    let resolve = |refs: &[String], own: Option<&str>| -> (Vec<String>, Vec<String>) {
        let mut ids_out: Vec<String> = Vec::new();
        let mut secs: Vec<String> = Vec::new();
        for l in refs {
            let Some(x) = labels.get(l) else { continue };
            match &x.statement {
                Some(id) if Some(id.as_str()) != own && !ids_out.contains(id) => ids_out.push(id.clone()),
                None if (x.kind == "section" || x.kind == "appendix") && !secs.contains(&x.number) => {
                    secs.push(x.number.clone());
                }
                _ => {}
            }
        }
        (ids_out, secs)
    };
    let dedup = |v: &[String]| {
        let mut out: Vec<String> = Vec::new();
        for x in v {
            if !out.contains(x) {
                out.push(x.clone());
            }
        }
        out
    };

    let mut statements: Vec<Statement> = stmts
        .iter()
        .enumerate()
        .map(|(k, s)| {
            let (refs, section_refs) = resolve(&s.refs, Some(&ids[k]));
            Statement {
                id: ids[k].clone(),
                env: s.env.clone(),
                kind: s.kind.clone(),
                number: s.number.clone(),
                title: s
                    .title
                    .clone()
                    .map(|r| detex_tokens(src, &toks, r, &ctx).replace('\n', " "))
                    .filter(|t| !t.is_empty()),
                label: s.label.clone(),
                section: s.section.clone(),
                loc: flat.loc(s.start, s.end),
                text: detex_tokens(src, &toks, s.content.clone(), &ctx),
                refs,
                section_refs,
                cites: dedup(&s.cites),
                proof: None,
            }
        })
        .collect();

    for p in &proofs {
        let mut sketch = false;
        let mut target = p.target;
        if let Some(opt) = &p.opt {
            let opt_text = detex_tokens(src, &toks, opt.clone(), &ctx);
            sketch = opt_text.to_lowercase().contains("sketch") || opt_text.to_lowercase().contains("idea");
            // "Proof of Theorem~\ref{thm:main}".
            let by_label = toks[opt.clone()].iter().enumerate().find_map(|(k, t)| match t.kind {
                Kind::Cmd(c) if is_ref_command(c) => {
                    read_group(&toks, opt.start + k + 1).and_then(|(r, _)| stmt_of_label(source(src, &toks, &r).trim()))
                }
                _ => None,
            });
            let by_text = || {
                PROOF_OF.captures(&opt_text).and_then(|c| {
                    let kind = c[1].to_lowercase();
                    statements.iter().find(|s| s.kind == kind && s.number == c[2]).map(|s| s.id.clone())
                })
            };
            if let Some(id) = by_label.or_else(by_text) {
                target = statements.iter().position(|s| s.id == id);
            } else if target.is_none()
                && let Some(s) = last_provable_before(&stmts, p.start)
                && statements[s].proof.is_none()
            {
                target = Some(s);
            }
        }
        let Some(s) = target else { continue };
        let (refs, _) = resolve(&p.refs, Some(&statements[s].id));
        let proof = Proof {
            loc: flat.loc(p.start, p.end),
            text: detex_tokens(src, &toks, p.content.clone(), &ctx),
            sketch,
            refs,
            cites: dedup(&p.cites),
        };
        // A full proof replaces a sketch given earlier.
        let replace = statements[s].proof.as_ref().is_none_or(|old| old.sketch && !proof.sketch);
        if replace {
            statements[s].proof = Some(proof);
        }
    }
    doc.statements = statements;

    // ----------------------------------------------------------- bibliography
    for (keys, _) in &cite_uses {
        for k in keys {
            if !doc.cited.contains(k) {
                doc.cited.push(k.clone());
            }
        }
    }
    for (item, r) in bib_items {
        let text = detex_tokens(src, &toks, r, &ctx).replace('\n', " ");
        doc.bibliography.push(BibItem { text, ..item });
    }
    let root_dir = dir_of(root);
    doc.bibs = doc.bib_files.iter().filter_map(|f| shelf(&join_path(root_dir, f)?)).collect();
    let mut listed: HashSet<&str> = doc.bibliography.iter().map(|b| b.key.as_str()).collect();
    let mut taken: Vec<BibItem> = Vec::new();
    for k in &doc.cited {
        if k == "*" {
            let all = doc.bibs.iter().flat_map(|b| b.items());
            taken.extend(all.filter(|i| listed.insert(i.key.as_str())).cloned());
        } else if let Some(i) = doc.bibs.iter().find_map(|b| b.get(k))
            && listed.insert(k)
        {
            taken.push(i.clone());
        }
    }
    drop(listed);
    let of = |package: &str| options.get(package).map(String::as_str);
    Labels::of(bib_style.as_deref(), of("natbib"), of("biblatex")).put(&mut taken);
    doc.bibliography.extend(taken);

    // ------------------------------------------------------------ references
    for u in &ref_uses {
        if !labels.contains_key(&u.label) {
            diag(&mut diags, Severity::Warning, "ref", format!("Reference to undefined label `{}`", u.label), u.at);
        }
    }
    let listed: HashSet<&str> = doc.bibliography.iter().map(|b| b.key.as_str()).collect();
    let empty = listed.is_empty() && doc.bibs.iter().all(|b| b.items().is_empty());
    for (keys, at) in &cite_uses {
        for k in keys {
            if !empty && !listed.contains(k.as_str()) && k != "*" {
                if !doc.missing.contains(k) {
                    doc.missing.push(k.clone());
                }
                diag(&mut diags, Severity::Warning, "cite", format!("Citation `{k}` is not in the bibliography"), *at);
            }
        }
    }
    doc.labels = label_order.iter().filter_map(|l| labels.get(l).cloned()).collect();

    // ----------------------------------------------------------------- chunks
    let mut start = body.start.min(n);
    let end = body.end.min(n);
    let mut k = start;
    let flush = |a: usize, b: usize, doc: &mut TexDoc| {
        if a >= b {
            return;
        }
        let text = detex_tokens(src, &toks, a..b, &ctx);
        if text.len() > 1 {
            doc.words += text.split_whitespace().count();
            doc.chunks.push(Chunk { loc: flat.loc(toks[a].start, toks[b - 1].end), text });
        }
    };
    while k < end {
        let boundary = match toks[k].kind {
            Kind::Par => true,
            Kind::Cmd(c) => section_level(c).is_some(),
            _ => false,
        };
        if boundary {
            flush(start, k, &mut doc);
            start = if toks[k].kind == Kind::Par { k + 1 } else { k };
            if start == k {
                // Keep the heading with its own chunk.
                k += 1;
                continue;
            }
        }
        k += 1;
    }
    flush(start, end, &mut doc);

    diags.sort_by_key(|d| (d.loc.file, d.loc.line));
    doc.diagnostics = diags;
    doc
}

fn skip_eq(toks: &[Token<'_>], i: usize) -> usize {
    match toks.get(i).map(|t| t.kind) {
        Some(Kind::Text(s)) if s.trim() == "=" || s.trim().is_empty() => i + 1,
        _ => i,
    }
}

fn macro_name(s: &str) -> Option<String> {
    let s = s.trim();
    let name = s.strip_prefix('\\')?;
    (!name.is_empty()).then(|| name.to_string())
}

fn statement_decl(decls: &HashMap<String, ThmDecl>, env: &str) -> Option<ThmDecl> {
    let bare = env.trim_end_matches('*');
    if let Some(d) = decls.get(env).or_else(|| decls.get(bare)) {
        return Some(d.clone());
    }
    if DEFAULT_ENVS.contains(&bare) {
        let kind = canonical_kind(bare)?;
        // Without a declaration every kind counts on its own.
        return Some(ThmDecl { title: capitalize(kind), counter: kind.to_string(), numbered: true });
    }
    None
}

fn section_prefix(sec: &[u32; 4], level: u8, appendix: bool) -> String {
    let depth = (level.max(1) as usize).min(3);
    let mut parts: Vec<String> = Vec::new();
    for (k, v) in sec.iter().take(depth).enumerate() {
        if *v == 0 && k > 0 {
            break;
        }
        parts.push(if k == 0 && appendix { alpha(*v) } else { v.to_string() });
    }
    if sec[0] == 0 { String::new() } else { parts.join(".") }
}

fn close_bibitem(items: &mut [(BibItem, Range<usize>)], at: usize) {
    if let Some((_, r)) = items.last_mut()
        && r.end == r.start
    {
        r.end = at;
    }
}

fn last_provable_before(stmts: &[StmtBuild], at: usize) -> Option<usize> {
    stmts
        .iter()
        .enumerate()
        .filter(|(_, s)| {
            s.end <= at && matches!(s.kind.as_str(), "theorem" | "lemma" | "corollary" | "proposition" | "claim")
        })
        .map(|(k, _)| k)
        .next_back()
}

/// Finds the file to compile for `path`: itself when it has
/// `\documentclass`, the target of a `% !TEX root = ...` line, or a file in
/// the same or a parent directory that includes it.
pub fn find_root(path: &str, text: &str, list: &dyn Fn(&str) -> Vec<String>, load: &Loader<'_>) -> String {
    static MAGIC: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?mi)^%\s*!\s*TEX\s+root\s*=\s*(\S+)").expect("valid regex"));
    static CLASS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^[^%\n]*\\documentclass").expect("valid regex"));
    if let Some(c) = MAGIC.captures(text)
        && let Some(p) = join_path(dir_of(path), &c[1])
    {
        return p;
    }
    if CLASS.is_match(text) {
        return path.to_string();
    }
    let mut dir = dir_of(path).to_string();
    loop {
        for candidate in list(&dir) {
            if candidate == path || !candidate.ends_with(".tex") {
                continue;
            }
            let Some(t) = load(&candidate) else { continue };
            if !CLASS.is_match(&t) {
                continue;
            }
            let flat = Flat::build(&candidate, &t, load);
            if flat.files.iter().any(|f| f == path) {
                return candidate;
            }
        }
        if dir.is_empty() {
            break;
        }
        dir = dir_of(&dir).to_string();
    }
    path.to_string()
}
