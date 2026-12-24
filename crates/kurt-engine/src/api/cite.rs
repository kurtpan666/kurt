//! Citing a paper of the library in the document being written: its entry
//! goes into the document's bibliography, once, and the reader gets the key.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use kurt_corpus::{Paper, bibtex, normalize};
use kurt_tex::bib::{Bib, BibItem, plain};
use kurt_tex::doc::{dir_of, join_path};
use kurt_tex::encoding::decode;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::tex::{Opened, open};
use crate::Shared;
use crate::error::{ApiError, ApiResult, blocking};
use crate::workspace;

#[derive(Debug, Deserialize)]
pub struct CiteBody {
    /// The paper, by its corpus id.
    id: String,
    /// The document: its root, any file of it, or a `.bib` file.
    path: String,
    /// The editor's buffer, when it differs from the file on disk.
    #[serde(default)]
    text: Option<String>,
}

/// What the document still needs. It is given to the editor rather than
/// written, so that it can be undone like anything typed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Insert {
    pub file: String,
    /// The 1-based line the text goes in front of,
    pub line: usize,
    /// or the place in that line, in UTF-16 units.
    #[serde(skip_serializing_if = "is_start")]
    pub column: usize,
    pub text: String,
}

fn is_start(column: &usize) -> bool {
    *column == 0
}

/// Whether a bibliography already has the paper, whatever its key there.
fn is_entry_of(item: &BibItem, p: &Paper) -> bool {
    let all = format!("{} {}", item.text, item.url);
    let eprint = normalize::parse_eprint(&item.url).or_else(|| normalize::eprint_from_text(&all));
    if let (Some(a), Some(b)) = (&eprint, &p.eprint) {
        return a == b;
    }
    let arxiv = normalize::arxiv_from_text(&all);
    if arxiv.is_some() && arxiv == p.arxiv {
        return true;
    }
    let doi = normalize::doi_from_text(&all).map(|d| d.to_lowercase());
    if doi.is_some() && doi == p.doi.as_ref().map(|d| d.to_lowercase()) {
        return true;
    }
    let words = |t: &str| plain(t).split_whitespace().collect::<Vec<_>>().join(" ");
    let title = words(&item.title);
    !title.is_empty() && title == words(&p.title)
}

/// The entry of a paper. CryptoBib has many papers twice, as published and
/// as they are on ePrint: the published one is what gets cited.
fn entry_in<'a>(bib: &'a Bib, p: &Paper) -> Option<&'a BibItem> {
    let ids = [Some(p.title.as_str()), p.eprint.as_deref(), p.arxiv.as_deref(), p.doi.as_deref()];
    let ids: Vec<&str> = ids.into_iter().flatten().collect();
    let found = bib.mentioning(&ids).filter(|i| is_entry_of(i, p));
    found.min_by_key(|i| format!("{} {}", i.venue, i.url).to_lowercase().contains("eprint"))
}

/// A document's own bibliography has fewer entries than this. Larger files
/// are collections that many documents share and nobody adds to by hand.
const OWN: usize = 4000;

/// Whether a file of the bibliography is the place for a new entry: not a
/// collection, nor one of the lists of abbreviations that go with it.
fn takes_entries(s: &Shared, rel: &str) -> bool {
    let Ok(path) = s.workspace.resolve(rel) else { return false };
    match s.shelf.get(&path).map(|b| b.items().len()) {
        None => true,
        Some(0) => s.workspace.read_text(rel).is_some_and(|t| !t.to_lowercase().contains("@string")),
        Some(n) => n < OWN,
    }
}

/// The first line on which `needle` occurs outside a comment.
fn line_of(text: &str, needle: &str) -> Option<usize> {
    text.lines().position(|l| l.find(needle).is_some_and(|at| !l[..at].contains('%') || l[..at].contains("\\%")))
}

/// Where a name joins those in `\bibliography{…}`: the line, counted from 1,
/// and the UTF-16 units before the closing brace.
fn end_of_list(text: &str) -> Option<(usize, usize)> {
    let first = line_of(text, "\\bibliography{")?;
    let from = text.split_inclusive('\n').take(first).map(str::len).sum::<usize>();
    let open = from + text[from..].find("\\bibliography{")?;
    let close = open + text[open..].find('}')?;
    let start = text[..close].rfind('\n').map_or(0, |i| i + 1);
    Some((text[..close].matches('\n').count() + 1, text[start..close].encode_utf16().count()))
}

pub async fn cite(State(s): State<Shared>, Json(b): Json<CiteBody>) -> ApiResult<Value> {
    let path = workspace::clean(&b.path)?;
    blocking(move || {
        let p = {
            let c = s.corpus.read().map_err(ApiError::internal)?;
            c.get(&b.id).cloned().ok_or_else(|| ApiError::NotFound(format!("no corpus paper `{}`", b.id)))?
        };
        let load = |f: &str| match &b.text {
            Some(t) if f == path => Some(t.clone()),
            _ => s.workspace.read_text(f),
        };
        let answer = |key: &str, file: Option<&str>, added: bool, inserts: Vec<Insert>| {
            Ok(Json(json!({
                "key": key, "command": format!("\\cite{{{key}}}"), "file": file, "added": added, "inserts": inserts,
            })))
        };
        if path.ends_with(".bib") {
            let bib = Bib::read(&load(&path).unwrap_or_default());
            if let Some(i) = entry_in(&bib, &p) {
                return answer(&i.key, Some(&path), false, Vec::new());
            }
            let key = bibtex::suggest_key(&p, |k| bib.get(k).is_some());
            append(&s, &path, &bibtex::entry(&p, &key))?;
            return answer(&key, Some(&path), true, Vec::new());
        }
        if !path.ends_with(".tex") {
            return Err(ApiError::BadRequest("open the LaTeX document to cite the paper in".into()));
        }

        let Opened { root, root_text, doc } = open(&s, &path, &load)?;
        let dir = dir_of(&root).to_string();
        let files: Vec<String> = doc.bib_files.iter().filter_map(|f| join_path(&dir, f)).collect();
        let bib = |f: &String| -> Option<Arc<Bib>> { s.shelf.get(&s.workspace.resolve(f).ok()?) };
        if let Some(i) = doc.written_out().find(|i| is_entry_of(i, &p)) {
            return answer(&i.key, None, false, Vec::new());
        }
        for f in &files {
            if let Some(i) = bib(f).as_deref().and_then(|b| entry_in(b, &p)) {
                return answer(&i.key, Some(f), false, Vec::new());
            }
        }
        let key = bibtex::suggest_key(&p, |k| doc.work(k).is_some());

        // A bibliography kept by hand: the item goes to its end.
        if files.is_empty()
            && let Some((file, line)) =
                doc.files.iter().find_map(|f| Some((f.clone(), line_of(&load(f)?, "\\end{thebibliography}")? + 1)))
        {
            let text = format!("\\bibitem{{{key}}}\n{}\n\n", item(&p));
            return answer(&key, None, true, vec![Insert { file, line, column: 0, text }]);
        }
        let own: Vec<&String> = files.iter().filter(|f| takes_entries(&s, f)).collect();
        if let Some(file) = own.iter().find(|f| bib(f).is_some()).or(own.first()) {
            append(&s, file, &bibtex::entry(&p, &key))?;
            return answer(&key, Some(file), true, Vec::new());
        }

        // No bibliography yet, or none of its own: a file beside the
        // document, and what brings it in.
        let file = join_path(&dir, "refs.bib").unwrap_or_else(|| "refs.bib".into());
        let there = bib(&file);
        let known = there.as_deref().and_then(|b| entry_in(b, &p));
        let key = match (known, there.as_deref()) {
            (Some(i), _) => i.key.clone(),
            (_, b) => bibtex::suggest_key(&p, |k| doc.work(k).is_some() || b.is_some_and(|b| b.get(k).is_some())),
        };
        if known.is_none() {
            append(&s, &file, &bibtex::entry(&p, &key))?;
        }
        if files.contains(&file) {
            return answer(&key, Some(&file), known.is_none(), Vec::new());
        }
        let says = |command: &str| doc.files.iter().any(|f| load(f).is_some_and(|t| line_of(&t, command).is_some()));
        let list = doc.files.iter().find_map(|f| Some((f.clone(), end_of_list(&load(f)?)?)));
        let mut inserts = Vec::new();
        let mut put = |before: &str, text: &str| {
            if let Some(line) = line_of(&root_text, before) {
                inserts.push(Insert { file: root.clone(), line: line + 1, column: 0, text: text.into() });
            }
        };
        if doc.packages.iter().any(|x| x == "biblatex") {
            put("\\begin{document}", "\\addbibresource{refs.bib}\n");
            if !says("\\printbibliography") {
                put("\\end{document}", "\\printbibliography\n");
            }
        } else if let Some((file, (line, column))) = list {
            inserts.push(Insert { file, line, column, text: ",refs".into() });
        } else {
            let style = if says("\\bibliographystyle{") { "" } else { "\\bibliographystyle{alpha}\n" };
            put("\\end{document}", &format!("{style}\\bibliography{{refs}}\n"));
        }
        answer(&key, Some(&file), known.is_none(), inserts)
    })
    .await
}

/// The paper as an item of a hand-written bibliography.
fn item(p: &Paper) -> String {
    let mut parts = Vec::new();
    if !p.authors.is_empty() {
        parts.push(p.authors.join(", "));
    }
    parts.push(p.title.clone());
    match (&p.venue, p.year()) {
        (Some(v), Some(y)) if !v.contains(&y.to_string()) => parts.push(format!("{v}, {y}")),
        (Some(v), _) => parts.push(v.clone()),
        (None, Some(y)) => parts.push(y.to_string()),
        _ => {}
    }
    let mut out = parts.iter().map(|x| x.trim_end_matches('.')).collect::<Vec<_>>().join(". ") + ".";
    if let Some(e) = &p.eprint {
        out.push_str(&format!(" Cryptology ePrint Archive, Paper {e}."));
    } else if let Some(u) = &p.url {
        out.push_str(&format!(" \\url{{{u}}}"));
    }
    out
}

/// Adds an entry at the end of a `.bib` file, creating it when needed.
fn append(s: &Shared, rel: &str, entry: &str) -> Result<(), ApiError> {
    let abs = s.workspace.resolve(rel)?;
    let turn = workspace::turn();
    let (mut text, encoding) = match std::fs::read(&abs) {
        Ok(b) => decode(&b),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Default::default(),
        // Never rewrite a file that could not be read.
        Err(e) => return Err(ApiError::BadRequest(format!("`{rel}` cannot be added to: {e}"))),
    };
    if !text.is_empty() {
        text.truncate(text.trim_end().len());
        text.push_str("\n\n");
    }
    text.push_str(entry.trim());
    text.push('\n');
    turn.write_text(&abs, &text, encoding).map(|_| ()).map_err(ApiError::internal)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_is_recognised_under_any_key() {
        let p = Paper {
            title: "PLONK: Permutations over Lagrange-bases".into(),
            eprint: Some("2019/953".into()),
            doi: Some("10.1000/xyz".into()),
            ..Paper::default()
        };
        let bib = Bib::read(
            "@misc{a, title={Plonk: permutations over {L}agrange-bases}}
             @misc{b, title={X}, howpublished={Cryptology {ePrint} Archive, Paper 2019/953}}
             @misc{c, title={X}, url={https://eprint.iacr.org/2019/953.pdf}}
             @misc{d, title={X}, doi={10.1000/XYZ}}
             @misc{e, title={Another paper}}
             @misc{f, title={PLONK: Permutations over Lagrange-bases}, url={https://eprint.iacr.org/2020/1}}
             @misc{g, title={{PLONK}: Permutations over {Lagrange} bases}, booktitle={C 2020}}",
        );
        let same: Vec<&str> = bib.items().iter().filter(|i| is_entry_of(i, &p)).map(|i| i.key.as_str()).collect();
        assert_eq!(same, ["a", "b", "c", "d", "g"]);
        // The published version before the one on ePrint.
        assert_eq!(entry_in(&bib, &p).unwrap().key, "a");
        let twice = "@misc{e, title={PLONK: Permutations over Lagrange-bases}, howpublished={ePrint 2019/953}}
             @misc{c, title={PLONK: Permutations over Lagrange-bases}, booktitle={C 2020}}";
        assert_eq!(entry_in(&Bib::read(twice), &p).unwrap().key, "c");
    }

    #[test]
    fn a_name_joins_the_list_of_files() {
        let t = "a\n% \\bibliography{x}\n\\bibliographystyle{alpha} é\\bibliography{a,\n  b}\n";
        assert_eq!(end_of_list(t), Some((4, 3)));
        assert_eq!(end_of_list("é𝔽\\bibliography{a}"), Some((1, 18)));
        assert_eq!(end_of_list("% \\bibliography{a}"), None);
    }

    #[test]
    fn comments_do_not_count() {
        let t = "\\begin{document}\n% \\end{document}\nhi 5\\% \\end{document}\n";
        assert_eq!(line_of(t, "\\end{document}"), Some(2));
        assert_eq!(line_of(t, "\\end{thebibliography}"), None);
    }
}
